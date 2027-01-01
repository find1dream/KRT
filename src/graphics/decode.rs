//! Turns transmitted data into pixels.

use std::io::{Cursor, Read};

use flate2::read::ZlibDecoder;
use png::{ColorType, Transformations};

use super::{Failure, Pixels};

/// Longest side of a picture.
const MAX_SIDE: u32 = 10_000;
/// Memory of one picture: enough for a screen with 8K resolution.
pub(super) const MAX_BYTES: usize = 128 << 20;
/// Raw data may come with this much more than its pixels need, e.g. when compression does not
/// help. What is too much is then reported precisely.
const SLACK: usize = 1 << 20;

const BAD_SIZE: Failure = Failure::invalid("unsupported image size");
const WRONG_LENGTH: Failure = Failure::invalid("the data does not match the image size");
const BAD_ZLIB: Failure = Failure::invalid("cannot decompress the data");
const BAD_PNG: Failure = Failure::invalid("cannot decode the PNG data");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Rgb { width: u32, height: u32 },
    Rgba { width: u32, height: u32 },
    Png,
}

/// How transmitted data has to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Encoding {
    format: Format,
    compressed: bool,
}

impl Encoding {
    /// From the keys `f`, `s`, `v` and `o`.
    pub fn new(
        format: u32,
        width: u32,
        height: u32,
        compression: Option<u8>,
    ) -> Result<Self, Failure> {
        let format = match format {
            0 | 32 => Format::Rgba { width, height },
            24 => Format::Rgb { width, height },
            100 => Format::Png,
            _ => return Err(Failure::invalid("unsupported image format")),
        };
        if format != Format::Png {
            check_size(width, height)?;
        }
        let compressed = match compression {
            None => false,
            Some(b'z') => true,
            Some(_) => return Err(Failure::invalid("unsupported compression")),
        };
        Ok(Self { format, compressed })
    }

    /// Size of the uncompressed data, or the most it may be.
    fn length(self) -> usize {
        match self.format {
            Format::Rgb { width, height } => width as usize * height as usize * 3,
            Format::Rgba { width, height } => width as usize * height as usize * 4,
            Format::Png => MAX_BYTES,
        }
    }

    /// Whether the data may become larger than what was transmitted.
    pub fn expands(self) -> bool {
        self.compressed || self.format == Format::Png
    }

    /// The most data worth keeping while it arrives.
    pub fn max_transmission(self) -> usize {
        self.length() + SLACK
    }

    /// Adds to `work` how many bytes came out of decompression, also if that fails later.
    pub fn decode(self, mut data: Vec<u8>, work: &mut usize) -> Result<Pixels, Failure> {
        if self.compressed {
            data = inflate(&data, self.length(), work)?;
        }
        let (width, height) = match self.format {
            Format::Png => return decode_png(&data, work),
            Format::Rgb { width, height } | Format::Rgba { width, height } => (width, height),
        };
        if data.len() != self.length() {
            return Err(WRONG_LENGTH);
        }
        let rgba = match self.format {
            Format::Rgb { .. } => rgb_to_rgba(&data),
            _ => data,
        };
        Ok(Pixels {
            width,
            height,
            rgba,
        })
    }
}

fn check_size(width: u32, height: u32) -> Result<(), Failure> {
    let sides = 1..=MAX_SIDE;
    if !sides.contains(&width)
        || !sides.contains(&height)
        || width as usize * height as usize * 4 > MAX_BYTES
    {
        return Err(BAD_SIZE);
    }
    Ok(())
}

/// Decompresses at most `limit` bytes; more is an error.
fn inflate(data: &[u8], limit: usize, work: &mut usize) -> Result<Vec<u8>, Failure> {
    let mut out = Vec::new();
    // One byte more shows that there is more.
    let result = ZlibDecoder::new(data)
        .take(limit as u64 + 1)
        .read_to_end(&mut out);
    *work += out.len();
    result.map_err(|_| BAD_ZLIB)?;
    if out.len() > limit {
        return Err(WRONG_LENGTH);
    }
    Ok(out)
}

fn rgb_to_rgba(data: &[u8]) -> Vec<u8> {
    let pixels = data.as_chunks::<3>().0;
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for [r, g, b] in pixels {
        rgba.extend_from_slice(&[*r, *g, *b, 255]);
    }
    rgba
}

fn decode_png(data: &[u8], work: &mut usize) -> Result<Pixels, Failure> {
    let limits = png::Limits { bytes: MAX_BYTES };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(data), limits);
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(|_| BAD_PNG)?;
    let (width, height) = reader.info().size();
    check_size(width, height)?;
    // png 0.18.1 panics on such a palette.
    let palette = reader.info().palette.as_ref();
    if palette.is_some_and(|palette| !palette.len().is_multiple_of(3)) {
        return Err(BAD_PNG);
    }
    *work += width as usize * height as usize * 4;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or(BAD_SIZE)?];
    let info = reader.next_frame(&mut buffer).map_err(|_| BAD_PNG)?;
    buffer.truncate(info.buffer_size());
    let rgba = match info.color_type {
        ColorType::Rgba => buffer,
        ColorType::Rgb => rgb_to_rgba(&buffer),
        ColorType::Grayscale => buffer.iter().flat_map(|v| [*v, *v, *v, 255]).collect(),
        ColorType::GrayscaleAlpha => {
            let pixels = buffer.as_chunks::<2>().0.iter();
            pixels.flat_map(|[v, a]| [*v, *v, *v, *a]).collect()
        }
        // Expanded by the transformation above.
        ColorType::Indexed => return Err(BAD_PNG),
    };
    Ok(Pixels {
        width,
        height,
        rgba,
    })
}
