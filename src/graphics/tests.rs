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
        (
            image.id,
            image.shown().pixels.width,
            image.shown().pixels.height
        ),
        (7, 1, 2)
    );
    assert_eq!(image.shown().pixels.rgba, [RED, BLUE].concat());

    // RGBA is the default, and without an id nobody wants a reply.
    assert_eq!(send(&mut graphics, "s=1,v=1", &[1, 2, 3, 4]), None);
    assert_eq!(graphics.images()[1].shown().pixels.rgba, [1, 2, 3, 4]);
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
        assert_eq!(
            graphics.images()[0].shown().pixels.rgba,
            expected,
            "{color:?}"
        );
    }
}

#[test]
fn compressed() {
    let mut graphics = Graphics::default();
    let data = zlib(&[RED, BLUE].concat());
    assert_eq!(send(&mut graphics, "o=z,s=2,v=1,i=1", &data), ok("i=1;OK"));
    assert_eq!(
        graphics.images()[0].shown().pixels.rgba,
        [RED, BLUE].concat()
    );
    let data = zlib(&png(
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        (1, 1),
        &RED,
    ));
    assert_eq!(send(&mut graphics, "o=z,f=100,i=1", &data), ok("i=1;OK"));
    assert_eq!(graphics.images()[0].shown().pixels.rgba, RED);
}

#[test]
fn chunks() {
    let mut graphics = Graphics::default();
    assert_eq!(send(&mut graphics, "s=2,v=1,i=3,m=1", &RED[..3]), None);
    assert_eq!(send(&mut graphics, "m=1", &[255, 0, 0]), None);
    assert!(graphics.images().is_empty(), "incomplete");
    assert_eq!(send(&mut graphics, "m=0", &[255, 255]), ok("i=3;OK"));
    assert_eq!(
        graphics.images()[0].shown().pixels.rgba,
        [RED, BLUE].concat()
    );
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
    assert_eq!(graphics.images()[0].shown().pixels.rgba, BLUE);
    // But not by something broken.
    send(&mut graphics, "s=5,v=1,i=1", &RED);
    assert_eq!(graphics.images()[0].shown().pixels.rgba, BLUE);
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

/// kitty's own `icat` names the action in every chunk.
#[test]
fn chunks_can_repeat_the_action() {
    for action in ["t", "T", "q"] {
        let mut graphics = Graphics::default();
        let first = format!("a={action},i=5,f=24,s=2,v=1,m=1");
        assert_eq!(send(&mut graphics, &first, &[1, 2, 3]), None);
        let last = format!("a={action},m=0");
        assert_eq!(
            send(&mut graphics, &last, &[4, 5, 6]),
            ok("i=5;OK"),
            "{action}"
        );
    }
}

#[test]
fn features_are_reported() {
    for (query, reply) in [
        ("i=31,e=T,U=1,C=1", "i=31,e=T,U=1,C=1;OK"),
        ("i=32,e=p,k=2,U=2,z=-5,c=3,H=1", "i=32,e=p,k=2,z=-5,c=3;OK"),
        ("i=32,e=p,k=3,C=0,x=0", "i=32,e=p;OK"),
        ("i=33,e=t,f=24,o=z,t=f", "i=33,e=t,f=24,o=z;OK"),
        ("i=33,e=t,f=32,t=d,c=1", "i=33,e=t;OK"),
        ("i=34,e=d,d=Z,z=1", "i=34,e=d,d=Z,z=1;OK"),
        ("i=35,e=r", "i=35;OK"),
        (
            "i=36,e=f,r=1,X=1,Y=5,z=-1,f=24",
            "i=36,e=f,r=1,X=1,Y=5,z=-1,f=24;OK",
        ),
        ("i=36,e=f,X=2,C=1", "i=36,e=f;OK"),
        ("i=37,e=a,s=3,v=1,s=4", "i=37,e=a,v=1;OK"),
        ("i=38,e=c,C=1,X=4,w=2,U=1", "i=38,e=c,C=1,X=4,w=2;OK"),
    ] {
        let mut graphics = Graphics::default();
        send(&mut graphics, "i=1,s=2,v=1,f=24,m=1", &[1, 2, 3]);
        assert_eq!(send(&mut graphics, &format!("a=q,{query}"), &[]), ok(reply));
        // An upload goes on.
        assert_eq!(send(&mut graphics, "m=0", &[4, 5, 6]), ok("i=1;OK"));
    }
    let mut graphics = Graphics::default();
    assert_eq!(send(&mut graphics, "a=q,e=T,U=1", &[]), None);
}

// ----- Animation -----

#[test]
fn frames_are_sent_in_chunks_and_numbered() {
    let mut graphics = Graphics::default();
    send(&mut graphics, "i=1,s=2,v=1", &[RED, RED].concat());
    assert_eq!(
        send(&mut graphics, "a=f,i=1,s=1,v=1,x=1,c=1,m=1", &BLUE[..3]),
        None
    );
    assert_eq!(send(&mut graphics, "a=f,m=0", &BLUE[3..]), ok("i=1,r=2;OK"));
    let reply = send(&mut graphics, "a=f,i=1,r=1,s=1,v=1", &BLUE);
    assert_eq!(reply, ok("i=1,r=1;OK"));
    assert_eq!(
        graphics.images()[0].shown().pixels.rgba,
        [BLUE, RED].concat()
    );
    assert_eq!(send(&mut graphics, "a=a,i=1,c=2", &[]), None);
    assert_eq!(
        graphics.images()[0].shown().pixels.rgba,
        [RED, BLUE].concat()
    );
    assert_eq!(
        send(&mut graphics, "a=c,i=1,r=2,c=1,C=1", &[]),
        ok("i=1;OK")
    );
    send(&mut graphics, "a=a,i=1,c=1", &[]);
    assert_eq!(
        graphics.images()[0].shown().pixels.rgba,
        [RED, BLUE].concat()
    );
}

#[test]
fn animation_commands_need_an_existing_image() {
    let mut graphics = Graphics::default();
    for control in [
        "a=f,i=7,s=1,v=1",
        "a=f,I=7,s=1,v=1",
        "a=a,i=7,s=3",
        "a=c,i=7,r=1,c=2",
    ] {
        assert_eq!(
            code(send(&mut graphics, control, &RED)),
            "ENOENT",
            "{control}"
        );
    }
    send(&mut graphics, "i=7,s=1,v=1", &RED);
    for (control, expected) in [
        ("a=f,i=7,s=2,v=1", "EINVAL"),
        ("a=f,i=7,s=1,v=1,c=5", "ENOENT"),
        ("a=f,i=7,t=f,s=1,v=1", "EPERM"),
        ("a=c,i=7,r=1,c=2", "ENOENT"),
        ("a=c,i=7,r=1,c=1", "EINVAL"),
    ] {
        assert_eq!(
            code(send(&mut graphics, control, &RED)),
            expected,
            "{control}"
        );
    }
}

#[test]
fn frames_are_deleted() {
    let mut graphics = Graphics::default();
    graphics.run(format!("a=T,i=1,s=1,v=1,q=2;{}", encode(&RED)).as_bytes());
    send(&mut graphics, "a=f,i=1,s=1,v=1", &BLUE);
    send(&mut graphics, "a=d,d=f,i=1", &[]);
    assert_eq!(graphics.images()[0].shown().pixels.rgba, BLUE);
    send(&mut graphics, "a=d,d=f,i=1", &[]);
    assert_eq!(graphics.images().len(), 1, "the last frame stays");
    assert_eq!(graphics.placement_count(), 1);
}

#[test]
fn frames_have_a_limit_of_their_own() {
    let mut graphics = Graphics::default();
    // 64 MB each.
    let large = zlib(&vec![255; 64 << 20]);
    let image = |id: u32| format!("i={id},s=4096,v=4096,o=z");
    let mut now = Instant::now();
    let mut send = |graphics: &mut Graphics, control: &str, data: &[u8]| {
        now += Duration::from_secs(10);
        let body = format!("{control};{}", encode(data));
        let reply = graphics.execute_at(body.as_bytes(), &canvas(), now).reply;
        let code = code(Some(reply.unwrap_or_else(|| ";".to_owned())));
        code.trim_end_matches("\x1b\\").to_owned()
    };
    send(&mut graphics, "a=T,i=1,s=1,v=1", &RED);
    send(&mut graphics, &image(2), &large);
    for _ in 0..7 {
        assert_eq!(send(&mut graphics, "a=f,i=2,s=1,v=1", &RED), "OK");
    }
    // The eighth does not fit, due to what is needed besides the pixels.
    assert_eq!(send(&mut graphics, "a=f,i=2,s=1,v=1", &RED), "ENOSPC");
    // Changing one is still possible.
    assert_eq!(send(&mut graphics, "a=f,i=2,r=3,s=1,v=1", &RED), "OK");
    let ids = |graphics: &Graphics| -> Vec<u32> {
        graphics.images().iter().map(|image| image.id).collect()
    };
    assert_eq!(
        ids(&graphics),
        [1, 2],
        "other images are not removed for frames"
    );
    // An animation that is not displayed makes room for another one.
    send(&mut graphics, &image(3), &large);
    assert_eq!(send(&mut graphics, "a=f,i=3,s=1,v=1", &RED), "OK");
    assert_eq!(ids(&graphics), [1, 3]);
    send(&mut graphics, "a=p,i=3", &[]);
    for _ in 0..6 {
        send(&mut graphics, "a=f,i=3,s=1,v=1", &RED);
    }
    send(&mut graphics, &image(4), &large);
    assert_eq!(send(&mut graphics, "a=f,i=4,s=1,v=1", &RED), "ENOSPC");
    assert_eq!(ids(&graphics), [1, 3, 4], "it is displayed");
}

#[test]
fn the_number_of_frames_is_limited() {
    let mut graphics = Graphics::default();
    send(&mut graphics, "i=1,s=1,v=1", &RED);
    let frame = format!("a=f,i=1,s=1,v=1;{}", encode(&RED));
    let failure = (0..10_000).find_map(|index| {
        let reply = graphics.run(frame.as_bytes())?;
        reply.contains("ENOSPC").then_some(index)
    });
    assert_eq!(failure, Some(4095));
}

#[test]
fn small_commands_cannot_cause_endless_copying() {
    let mut graphics = Graphics::default();
    let row = zlib(&vec![255; 64 << 20]);
    let now = Instant::now();
    send(&mut graphics, "i=2,s=4096,v=4096,o=z", &row);
    let edit = format!("a=f,i=2,r=1,s=1,v=1;{}", encode(&RED));
    let count = (0..1000)
        .take_while(|_| {
            let reply = graphics.execute_at(edit.as_bytes(), &canvas(), now).reply;
            reply.is_some_and(|reply| reply.contains("OK"))
        })
        .count();
    assert!((10..200).contains(&count), "{count}");
}

#[test]
fn many_animations_share_their_time() {
    let mut graphics = Graphics::default();
    // 1023x256 pixels are a bit less than a megabyte.
    let large = zlib(&vec![255; 4 * 1023 * 256]);
    for id in 1..=40 {
        let command = format!("a=T,i={id},s=1023,v=256,o=z;{}", encode(&large));
        graphics.run(command.as_bytes());
        graphics.run(format!("a=f,i={id},z=1,s=1,v=1;{}", encode(&RED)).as_bytes());
        graphics.run(format!("a=a,i={id},r=1,z=1,s=3").as_bytes());
    }
    let visible = graphics.images().iter().map(|image| image.key).collect();
    let mut now = Instant::now();
    let start = now;
    let mut drawn = 0;
    while now < start + Duration::from_secs(1) {
        let (changed, next) = graphics.advance(&visible, now);
        drawn += usize::from(changed);
        // Asking too early changes nothing.
        let (early, same) = graphics.advance(&visible, now);
        assert!(!changed || (!early && same == next));
        now = next
            .expect("they run")
            .max(now + Duration::from_micros(100));
    }
    assert!(
        (5..=20).contains(&drawn),
        "{drawn} pictures with 40 MB each"
    );
}

#[test]
fn compressed_frames_go_on_when_there_is_much_to_do() {
    // Frames often contain only what changed.
    for rows in [512, 500] {
        let mut graphics = Graphics::default();
        let pixels = encode(&zlib(&vec![7; 2048 * rows]));
        let mut now = Instant::now();
        let mut send = |graphics: &mut Graphics, action: &str| {
            now += Duration::from_millis(1);
            let body = format!("{action}i=1,s=512,v={rows},o=z;{pixels}");
            let reply = graphics.execute_at(body.as_bytes(), &canvas(), now).reply;
            reply.is_some_and(|reply| reply.contains("OK"))
        };
        let image = encode(&zlib(&vec![7; 1 << 20]));
        let body = format!("i=1,s=512,v=512,o=z;{image}");
        graphics.execute_at(body.as_bytes(), &canvas(), Instant::now());
        assert!(send(&mut graphics, "a=f,"));
        // Nearly all of it at once.
        graphics.allowance.spend(WORK_BURST as usize - (4 << 20));
        let accepted: Vec<bool> = (0..80).map(|_| send(&mut graphics, "a=f,r=2,")).collect();
        let late = accepted[40..].iter().filter(|ok| **ok).count();
        assert!((3..30).contains(&late), "{late} of 40 with {rows} rows");
    }
}

#[test]
fn a_frame_larger_than_its_image_is_refused_without_harm() {
    let mut graphics = Graphics::default();
    assert_eq!(send(&mut graphics, "i=1,s=1,v=1", &RED), ok("i=1;OK"));
    let reply = send(&mut graphics, "a=f,i=1,s=2,v=1", &[RED, RED].concat());
    assert!(reply.is_some_and(|reply| reply.contains("EINVAL")));
    let reply = send(&mut graphics, "i=2,s=1,v=1,o=z", &zlib(&RED));
    assert_eq!(reply, ok("i=2;OK"));
}

#[test]
fn an_animation_starts_even_if_there_is_much_to_do() {
    let mut graphics = Graphics::default();
    let now = Instant::now();
    let pixels = encode(&vec![7; 4096]);
    for action in ["", "a=f,", "a=f,"] {
        let body = format!("{action}i=1,s=32,v=32;{pixels}");
        graphics.execute_at(body.as_bytes(), &canvas(), now);
    }
    graphics.allowance.spend(1 << 30);
    graphics.execute_at(b"a=a,i=1,s=3,c=2", &canvas(), now);
    let film = &graphics.images[0].film;
    assert!(film.is_animated() && !film.shows(2));
}
