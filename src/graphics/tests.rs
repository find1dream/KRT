use std::io::Write;
use std::time::Duration;

use proptest::prelude::*;

use super::*;
use crate::base64::encode;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn canvas() -> Canvas {
    Canvas {
        alternate: false,
        top: 0,
        size: crate::term::Size::new(80, 24),
        cursor: crate::term::Point::default(),
        cell: (10, 20),
    }
}

impl Graphics {
    fn run(&mut self, body: &[u8]) -> Option<String> {
        self.execute(body, &canvas()).reply
    }
}

/// Sends one command and returns the reply without its frame.
fn send(graphics: &mut Graphics, control: &str, data: &[u8]) -> Option<String> {
    let reply = graphics.run(format!("{control};{}", encode(data)).as_bytes())?;
    let inner = reply.strip_prefix("\x1b_G")?.strip_suffix("\x1b\\")?;
    Some(inner.to_owned())
}

fn ok(text: &str) -> Option<String> {
    Some(text.to_owned())
}

/// The error code of a reply.
fn code(reply: Option<String>) -> String {
    let reply = reply.expect("a reply");
    let message = reply.split_once(';').expect("a message").1;
    message.split(':').next().unwrap_or_default().to_owned()
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn png(color: png::ColorType, depth: png::BitDepth, size: (u32, u32), data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, size.0, size.1);
    encoder.set_color(color);
    encoder.set_depth(depth);
    if color == png::ColorType::Indexed {
        encoder.set_palette([255, 0, 0, 0, 0, 255].as_slice());
        encoder.set_trns([255, 128].as_slice());
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn support_is_detected_without_keeping_an_image() {
    let mut graphics = Graphics::default();
    let reply = graphics.run(b"i=31,s=1,v=1,a=q,t=d,f=24;AAAA");
    assert_eq!(reply.as_deref(), Some("\x1b_Gi=31;OK\x1b\\"));
    assert!(graphics.images().is_empty());
}

#[test]
fn rgb_and_rgba() {
    let mut graphics = Graphics::default();
    let reply = send(&mut graphics, "f=24,s=1,v=2,i=7", &[255, 0, 0, 0, 0, 255]);
    assert_eq!(reply, ok("i=7;OK"));
    let image = &graphics.images()[0];
    assert_eq!(
        (image.id, image.pixels.width, image.pixels.height),
        (7, 1, 2)
    );
    assert_eq!(image.pixels.rgba, [RED, BLUE].concat());

    // RGBA is the default, and without an id nobody wants a reply.
    assert_eq!(send(&mut graphics, "s=1,v=1", &[1, 2, 3, 4]), None);
    assert_eq!(graphics.images()[1].pixels.rgba, [1, 2, 3, 4]);
}

#[test]
fn png_of_every_kind() {
    use png::{BitDepth, ColorType};
    let cases: [(ColorType, BitDepth, &[u8], [u8; 8]); 5] = [
        (
            ColorType::Rgb,
            BitDepth::Eight,
            &[1, 2, 3, 4, 5, 6],
            [1, 2, 3, 255, 4, 5, 6, 255],
        ),
        (
            ColorType::Rgba,
            BitDepth::Eight,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            [1, 2, 3, 4, 5, 6, 7, 8],
        ),
        (
            ColorType::Indexed,
            BitDepth::One,
            &[0b0100_0000],
            [255, 0, 0, 255, 0, 0, 255, 128],
        ),
        (
            ColorType::Grayscale,
            BitDepth::Sixteen,
            &[9, 0, 8, 0],
            [9, 9, 9, 255, 8, 8, 8, 255],
        ),
        (
            ColorType::GrayscaleAlpha,
            BitDepth::Eight,
            &[9, 1, 8, 2],
            [9, 9, 9, 1, 8, 8, 8, 2],
        ),
    ];
    for (color, depth, data, expected) in cases {
        let mut graphics = Graphics::default();
        let data = png(color, depth, (2, 1), data);
        assert_eq!(
            send(&mut graphics, "f=100,i=1", &data),
            ok("i=1;OK"),
            "{color:?}"
        );
        assert_eq!(graphics.images()[0].pixels.rgba, expected, "{color:?}");
    }
}

#[test]
fn compressed() {
    let mut graphics = Graphics::default();
    let data = zlib(&[RED, BLUE].concat());
    assert_eq!(send(&mut graphics, "o=z,s=2,v=1,i=1", &data), ok("i=1;OK"));
    assert_eq!(graphics.images()[0].pixels.rgba, [RED, BLUE].concat());
    let data = zlib(&png(
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        (1, 1),
        &RED,
    ));
    assert_eq!(send(&mut graphics, "o=z,f=100,i=1", &data), ok("i=1;OK"));
    assert_eq!(graphics.images()[0].pixels.rgba, RED);
}

#[test]
fn chunks() {
    let mut graphics = Graphics::default();
    assert_eq!(send(&mut graphics, "s=2,v=1,i=3,m=1", &RED[..3]), None);
    assert_eq!(send(&mut graphics, "m=1", &[255, 0, 0]), None);
    assert!(graphics.images().is_empty(), "incomplete");
    assert_eq!(send(&mut graphics, "m=0", &[255, 255]), ok("i=3;OK"));
    assert_eq!(graphics.images()[0].pixels.rgba, [RED, BLUE].concat());
}

#[test]
fn a_new_command_ends_an_unfinished_upload() {
    let mut graphics = Graphics::default();
    send(&mut graphics, "s=9,v=9,i=3,m=1", &[0; 3]);
    assert_eq!(send(&mut graphics, "a=t,s=1,v=1,i=4", &RED), ok("i=4;OK"));
    send(&mut graphics, "s=1,v=1,i=5,m=1", &[]);
    send(&mut graphics, "a=d", &[]);
    send(&mut graphics, "m=0", &RED);
    let ids: Vec<u32> = graphics.images().iter().map(|image| image.id).collect();
    assert!(!ids.contains(&3) && !ids.contains(&5), "{ids:?}");
}

#[test]
fn a_used_id_is_replaced() {
    let mut graphics = Graphics::default();
    send(&mut graphics, "s=1,v=1,i=1", &RED);
    send(&mut graphics, "s=1,v=1,i=1", &BLUE);
    assert_eq!(graphics.images().len(), 1);
    assert_eq!(graphics.images()[0].pixels.rgba, BLUE);
    // But not by something broken.
    send(&mut graphics, "s=5,v=1,i=1", &RED);
    assert_eq!(graphics.images()[0].pixels.rgba, BLUE);
}

#[test]
fn numbers_get_a_free_id() {
    let mut graphics = Graphics::default();
    send(&mut graphics, "s=1,v=1,i=1", &RED);
    assert_eq!(send(&mut graphics, "s=1,v=1,I=13", &RED), ok("i=2,I=13;OK"));
    assert_eq!(send(&mut graphics, "s=1,v=1,I=13", &RED), ok("i=3,I=13;OK"));
    assert_eq!(graphics.images().len(), 3);
    assert_eq!(code(send(&mut graphics, "s=1,v=1,i=1,I=2", &RED)), "EINVAL");
}

#[test]
fn replies_can_be_suppressed() {
    let mut graphics = Graphics::default();
    assert_eq!(send(&mut graphics, "s=1,v=1,i=1,q=1", &RED), None);
    assert!(send(&mut graphics, "s=2,v=1,i=1,q=1", &RED).is_some());
    assert_eq!(send(&mut graphics, "s=2,v=1,i=1,q=2", &RED), None);
    assert_eq!(send(&mut graphics, "s=1,v=1,i=1,q=2", &RED), None);
}

#[test]
fn bad_data_is_refused() {
    let small_png = png(png::ColorType::Rgba, png::BitDepth::Eight, (1, 1), &RED);
    let cases: [(&str, &[u8]); 12] = [
        ("s=2,v=1", &RED),
        ("s=1,v=1", &[0; 5]),
        ("s=0,v=1", &[]),
        ("v=1", &RED),
        ("s=1,v=1,o=z", &RED),
        ("s=1,v=1,o=z", &zlib(&[0; 5])),
        ("s=1,v=1,o=s", &RED),
        ("s=1,v=1,f=8", &[1]),
        ("s=1,v=1,f=99", &RED),
        ("f=100", b"GIF89a"),
        ("f=100", &small_png[..small_png.len() / 2]),
        ("s=100000,v=1", &RED),
    ];
    for (control, data) in cases {
        let mut graphics = Graphics::default();
        let reply = send(&mut graphics, &format!("i=1,{control}"), data);
        assert_eq!(code(reply), "EINVAL", "{control}");
        assert!(graphics.images().is_empty(), "{control}");
    }
    let mut graphics = Graphics::default();
    let reply = graphics.run(b"i=1,s=1,v=1;****");
    assert!(reply.is_some_and(|reply| reply.contains("EINVAL")));
}

/// Files would let a remote program find out about them.
#[test]
fn only_the_escape_code_itself_may_carry_data() {
    for medium in ["f", "F", "t", "T", "s", "S"] {
        for action in ["t", "q"] {
            let mut graphics = Graphics::default();
            let control = format!("i=1,a={action},f=100,t={medium}");
            let reply = send(&mut graphics, &control, b"/etc/passwd");
            assert_eq!(code(reply), "EPERM", "{medium}");
        }
    }
}

#[test]
fn malformed_commands_are_ignored() {
    for body in [
        "",
        ";",
        "a",
        "a=",
        "=1",
        "s=x",
        "aa=t",
        "s=-1",
        "i=99999999999",
        "i=1,,s=1",
    ] {
        let mut graphics = Graphics::default();
        assert_eq!(
            graphics.run(format!("{body};AAAA").as_bytes()),
            None,
            "{body:?}"
        );
        assert!(graphics.images().is_empty());
    }
}

/// A few kilobytes that decompress to a gigabyte.
#[test]
fn compression_bombs_stay_small() {
    let bomb = zlib(&vec![0; 64 << 20]);
    let mut graphics = Graphics::default();
    let start = std::time::Instant::now();
    assert_eq!(
        code(send(&mut graphics, "i=1,s=1,v=1,o=z", &bomb)),
        "EINVAL"
    );
    assert_eq!(code(send(&mut graphics, "i=1,f=100,o=z", &bomb)), "EINVAL");
    assert!(start.elapsed().as_secs() < 5);
}

/// The size in the header of a PNG must not be believed blindly.
#[test]
fn huge_png_is_refused() {
    let mut data = png(png::ColorType::Rgba, png::BitDepth::Eight, (1, 1), &RED);
    data[16..24].copy_from_slice(&[0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff]);
    let crc = flate2::Crc::new();
    let crc = {
        let mut crc = crc;
        crc.update(&data[12..29]);
        crc.sum()
    };
    data[29..33].copy_from_slice(&crc.to_be_bytes());
    let mut graphics = Graphics::default();
    assert_eq!(code(send(&mut graphics, "i=1,f=100", &data)), "EINVAL");
}

#[test]
fn old_images_make_room() {
    let mut graphics = Graphics::default();
    // 64 MB each.
    let data = zlib(&vec![0; 4096 * 4096 * 4]);
    for id in 1..=6 {
        let reply = send(&mut graphics, &format!("i={id},s=4096,v=4096,o=z"), &data);
        assert_eq!(reply, Some(format!("i={id};OK")));
    }
    let ids: Vec<u32> = graphics.images().iter().map(|image| image.id).collect();
    assert_eq!(ids, [3, 4, 5, 6]);
}

#[test]
fn many_tiny_images_are_limited_too() {
    let mut graphics = Graphics::default();
    for _ in 0..10_000 {
        send(&mut graphics, "s=1,v=1", &RED);
    }
    assert!(graphics.images().len() <= MAX_IMAGES);
}

/// An upload that never ends must not grow without limit.
#[test]
fn endless_uploads_are_given_up() {
    let mut graphics = Graphics::default();
    let chunk = format!("m=1;{}", encode(&vec![0; 3 << 20]));
    send(&mut graphics, "i=1,s=1,v=1,m=1", &[]);
    for _ in 0..3 {
        assert_eq!(graphics.run(chunk.as_bytes()), None);
    }
    assert!(graphics.pending_bytes() < 8 << 20);
    assert_eq!(code(send(&mut graphics, "m=0", &[])), "EFBIG");
}

proptest! {
    #[test]
    fn nothing_panics(
        commands in prop::collection::vec(("[a-zA-Z]=[a-zA-Z0-9-]{0,4}(,[a-zA-Z]=[0-9]{1,3}){0,6}", any::<Vec<u8>>()), 1..6),
        raw in any::<Vec<u8>>(),
    ) {
        let mut graphics = Graphics::default();
        for (control, data) in commands {
            send(&mut graphics, &control, &data);
        }
        graphics.run(&raw);
    }
}

/// png 0.18.1 panics on a palette whose length is not a multiple of three.
#[test]
fn a_broken_palette_is_refused() {
    let data = b"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAMAAAAoyzS7AAAABFBMVEUBAQEBY8Gi/wAAAApJREFUeNpjYAAAAAIAAeUn3vwAAAAASUVORK5CYII=";
    let data = crate::base64::decode(data).unwrap();
    for control in ["i=1,f=100", "i=1,f=100,a=q"] {
        let reply = send(&mut Graphics::default(), control, &data);
        assert_eq!(code(reply), "EINVAL");
    }
    let reply = send(&mut Graphics::default(), "i=1,f=100,o=z", &zlib(&data));
    assert_eq!(code(reply), "EINVAL");
}

/// A few kilobytes of commands must not keep the processor busy for minutes.
#[test]
fn cheap_commands_cannot_cause_endless_work() {
    use png::{BitDepth, ColorType};
    let data = png(
        ColorType::Grayscale,
        BitDepth::One,
        (8192, 4096),
        &vec![0; 1024 * 4096],
    );
    let data = zlib(&data);
    assert!(data.len() < 1000);
    let body = format!("i=1,a=q,f=100,o=z;{}", encode(&data));
    let mut graphics = Graphics::default();
    let now = Instant::now();
    let mut decoded = |now| {
        graphics.clear();
        let replies = (0..20).map(|_| graphics.execute_at(body.as_bytes(), &canvas(), now).reply);
        replies
            .filter(|reply| reply.as_ref().is_some_and(|reply| reply.contains("OK")))
            .count()
    };
    // 138 MB each, and the last one may exceed the allowance.
    assert_eq!(decoded(now), 4);
    assert_eq!(decoded(now), 0);
    // The allowance comes back, but does not pile up.
    assert_eq!(decoded(now + Duration::from_secs(1)), 2);
    assert_eq!(decoded(now + Duration::from_secs(3600)), 4);
    // Data that is not compressed costs the program as much as KRT.
    assert_eq!(send(&mut graphics, "i=1,a=q,s=1,v=1", &RED), ok("i=1;OK"));
}

#[test]
fn the_largest_image() {
    use png::{BitDepth, ColorType};
    let gray = |size: (u32, u32)| {
        let data = vec![0; size.0.div_ceil(8) as usize * size.1 as usize];
        png(ColorType::Grayscale, BitDepth::One, size, &data)
    };
    for (size, fits) in [
        ((8192, 4096), true),
        ((8192, 4097), false),
        ((10_000, 1), true),
        ((10_001, 1), false),
        ((1, 10_001), false),
    ] {
        let reply = send(&mut Graphics::default(), "i=1,f=100", &gray(size));
        assert_eq!(reply == ok("i=1;OK"), fits, "{size:?}");
        let control = format!("i=1,s={},v={},m=1", size.0, size.1);
        let mut graphics = Graphics::default();
        send(&mut graphics, &control, &[]);
        let refused = code(send(&mut graphics, "m=0", &[])) == "EINVAL"
            && decode::Encoding::new(32, size.0, size.1, None).is_err();
        assert_eq!(!refused, fits, "{size:?}");
    }
}

#[test]
fn later_chunks_can_ask_for_silence_and_name_the_action() {
    let mut graphics = Graphics::default();
    send(&mut graphics, "s=1,v=1,i=3,m=1", &RED[..3]);
    assert_eq!(send(&mut graphics, "q=2,m=0", &RED[3..]), None);
    assert_eq!(graphics.images().len(), 1);
    send(&mut graphics, "s=1,v=1,i=4,m=1", &RED[..3]);
    assert_eq!(send(&mut graphics, "a=f,m=0", &RED[3..]), ok("i=4;OK"));
}

#[test]
fn many_numbered_images_are_named_quickly() {
    let mut graphics = Graphics::default();
    let mut last = None;
    for _ in 0..5000 {
        let reply = send(&mut graphics, "s=1,v=1,I=1", &RED);
        assert_ne!(reply, last);
        last = reply;
    }
    assert_eq!(last, ok("i=5000,I=1;OK"));
}

#[test]
fn decompression_stops_at_the_limit() {
    let encoding = decode::Encoding::new(32, 10, 10, Some(b'z')).unwrap();
    let mut work = 0;
    let result = encoding.decode(zlib(&vec![0; 1 << 20]), &mut work);
    assert!(result.is_err());
    assert_eq!(work, 401, "one byte more than the pixels");
}

#[test]
fn clearing_forgets_images_and_uploads() {
    let mut graphics = Graphics::default();
    send(&mut graphics, "i=1,s=1,v=1", &RED);
    send(&mut graphics, "i=2,s=1,v=1,m=1", &[]);
    graphics.clear();
    assert!(graphics.images().is_empty());
    assert_eq!(graphics.pending_bytes(), 0);
    send(&mut graphics, "m=0", &RED);
    assert!(graphics.images().is_empty());
}
