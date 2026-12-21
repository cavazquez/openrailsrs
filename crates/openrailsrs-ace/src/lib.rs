//! Decoder for MSTS `.ace` (Asynchronous Compressed Encoding) textures.
//!
//! Implements the format exactly as Open Rails does in `AceFile.cs`.
//!
//! # SIMISA container
//!
//! Two on-disk layouts are recognised:
//!
//! - **Compressed** (`SIMISA@F` magic): 8-byte magic + `u32` uncompressed size +
//!   `@@@@` + ZLIB-framed DEFLATE payload.  The payload is decompressed before
//!   parsing the ACE body.
//! - **Uncompressed** (`SIMISA@@@@@@@@@@` magic): 16-byte magic, ACE body follows
//!   immediately.
//!
//! A third, project-internal `@ACE` magic is used only by synthetic test
//! fixtures produced by [`write_synthetic_ace`].
//!
//! # ACE body
//!
//! ```text
//! [0..3]    u32  magic = 0x00000001
//! [4..7]    i32  options  (bit 0x01 = mipmaps; bit 0x10 = RawData/DXT)
//! [8..11]   i32  width
//! [12..15]  i32  height
//! [16..19]  i32  surfaceFormat  (only when RawData: 0x12=DXT1, 0x14=DXT3, 0x16=DXT5)
//! [20..23]  i32  channelCount
//! [24..151] u8×128  misc (ignored)
//! [152..]   channelCount × { u64 size (1 or 8 bpp), u64 type (2=Mask 3=R 4=G 5=B 6=A) }
//! ```
//!
//! Followed by image data in one of two formats:
//!
//! - **RawData** (`options & 0x10`): per-mip DXT blocks prefixed with a `i32` length.
//! - **Structured** (otherwise): per-scanline channels packed sequentially.

use std::{io::Read, path::Path};

use thiserror::Error;

mod dds;
pub use dds::write_dds;
mod dds_validation;
pub use dds_validation::{DdsInfo, validate_dds};

// ── Synthetic test-fixture magic (project-internal, not MSTS) ───────────────
const ACE_MAGIC: &[u8; 4] = b"@ACE";
// ── SIMISA container prefixes ────────────────────────────────────────────────
const SIMISA_COMPRESSED: &[u8; 8] = b"SIMISA@F";
const SIMISA_UNCOMPRESSED: &[u8; 16] = b"SIMISA@@@@@@@@@@";
/// Ceiling for encoded bytes, expanded bytes and retained decoded pixels.
pub const DEFAULT_ACE_LIMIT: usize = 256 * 1024 * 1024;

// ── OR SimisAceFormatOptions flags ───────────────────────────────────────────
const OPT_MIPMAPS: u32 = 0x01;
const OPT_RAW_DATA: u32 = 0x10;

// ── OR SimisAceChannelId ─────────────────────────────────────────────────────
const CH_MASK: u64 = 2;
const CH_RED: u64 = 3;
const CH_GREEN: u64 = 4;
const CH_BLUE: u64 = 5;
const CH_ALPHA: u64 = 6;

/// Pixel format of the decoded texture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AceFormat {
    /// 8 bits per channel, RGBA byte order.
    Rgba8,
    Dxt1,
    Dxt3,
    Dxt5,
}

impl AceFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            AceFormat::Rgba8 => "RGBA8",
            AceFormat::Dxt1 => "DXT1",
            AceFormat::Dxt3 => "DXT3",
            AceFormat::Dxt5 => "DXT5",
        }
    }
}

/// One decoded mip level (RGBA8).
#[derive(Clone, Debug)]
pub struct AceMipLevel {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// In-memory ACE file with mip 0 decoded to RGBA8.
#[derive(Clone, Debug)]
pub struct AceFile {
    pub width: u32,
    pub height: u32,
    pub format: AceFormat,
    pub mips_count: u8,
    /// Decoded mip 0, RGBA8 byte order, length = `width * height * 4`.
    pub mip0: Vec<u8>,
    /// Full mip chain (level 0 = full size). Empty when only mip0 was decoded.
    pub mips: Vec<AceMipLevel>,
    /// Authored DXT blocks, one entry per mip, for lossless DDS export/GPU upload.
    /// Empty for structured RGBA textures. CPU pixels remain available for
    /// alpha classification and cab instruments.
    pub compressed_mips: Vec<Vec<u8>>,
    /// True if the alpha channel originated from a 1-bit MASK channel (kind=2),
    /// meaning pixels are binary (0 or 255 only). Use `AlphaMode::Mask` not
    /// `AlphaMode::Blend` for correct cutout rendering without depth-sort artefacts.
    /// False when alpha comes from a full 8-bit ALPHA channel (kind=6) or when
    /// there is no alpha at all.
    pub has_mask_channel: bool,
    /// Number of alpha bits (0, 1 for Mask, 8 for Alpha) as defined in Open Rails.
    pub alpha_bits: u8,
}

#[derive(Debug, Error)]
pub enum AceError {
    #[error("ace file is too short ({0} bytes)")]
    Truncated(usize),
    #[error("unknown ace magic at byte {offset}")]
    UnknownMagic { offset: usize },
    #[error("unsupported ace pixel format {0:#X}")]
    UnsupportedFormat(u32),
    #[error("invalid dimensions {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("invalid texture mip chain")]
    InvalidMipChain,
    #[error("invalid or incomplete ACE color channels")]
    InvalidChannels,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("png encoding error: {0}")]
    Png(#[from] image::ImageError),
    #[error("decompression error: {0}")]
    Decompress(String),
    #[error("ace texture exceeds its {limit}-byte memory limit")]
    LimitExceeded { limit: usize },
}

/// Read and decode an `.ace` file from disk.
pub fn read_ace(path: impl AsRef<Path>) -> Result<AceFile, AceError> {
    read_ace_limited(path, DEFAULT_ACE_LIMIT)
}

/// Read a texture without trusting its file size or compression header.
pub fn read_ace_limited(path: impl AsRef<Path>, maximum_bytes: usize) -> Result<AceFile, AceError> {
    let file = std::fs::File::open(path.as_ref())?;
    let mut bytes = Vec::new();
    file.take((maximum_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    AceFile::read_bytes_limited(&bytes, maximum_bytes)
}

/// Encode `mip0` to a PNG file at `path`.
pub fn write_png(ace: &AceFile, path: impl AsRef<Path>) -> Result<(), AceError> {
    let img = image::RgbaImage::from_raw(ace.width, ace.height, ace.mip0.clone()).ok_or(
        AceError::InvalidDimensions {
            width: ace.width,
            height: ace.height,
        },
    )?;
    img.save(path.as_ref())?;
    Ok(())
}

impl AceFile {
    /// Parse an in-memory ACE byte stream.
    ///
    /// Detects all supported container formats and dispatches to the
    /// appropriate body parser.
    pub fn read_bytes(bytes: &[u8]) -> Result<Self, AceError> {
        Self::read_bytes_limited(bytes, DEFAULT_ACE_LIMIT)
    }

    /// Limit both decompression and decoded pixel allocations. The declared
    /// SIMISA size is not trusted: a forged small size cannot bypass this limit.
    pub fn read_bytes_limited(bytes: &[u8], maximum_bytes: usize) -> Result<Self, AceError> {
        if bytes.len() > maximum_bytes {
            return Err(AceError::LimitExceeded {
                limit: maximum_bytes,
            });
        }
        if bytes.starts_with(SIMISA_COMPRESSED) {
            // Compressed: SIMISA@F + u32 uncompressed_size + @@@@ + zlib(DEFLATE)
            // The zlib stream (0x78 0x9C …) starts at byte 16.
            if bytes.len() < 18 {
                return Err(AceError::Truncated(bytes.len()));
            }
            let decompressed = zlib_decompress(&bytes[16..], maximum_bytes)?;
            parse_or_body(&decompressed, maximum_bytes)
        } else if bytes.starts_with(SIMISA_UNCOMPRESSED) {
            // Uncompressed: 16-byte SIMISA header, body at offset 16.
            parse_or_body(&bytes[16..], maximum_bytes)
        } else if bytes.len() >= 4 && bytes[..4] == *ACE_MAGIC {
            // Project-internal synthetic format used by test fixtures.
            parse_synthetic_body(&bytes[4..], maximum_bytes)
        } else {
            Err(AceError::UnknownMagic { offset: 0 })
        }
    }
}

// ── OR body parser ────────────────────────────────────────────────────────────

/// Parse an ACE body after the SIMISA container header has been consumed.
///
/// Layout matches Open Rails `AceFile.cs :: Texture2DFromReader`.
fn parse_or_body(body: &[u8], maximum_bytes: usize) -> Result<AceFile, AceError> {
    // 4-byte magic
    if body.get(..4) != Some(b"\x01\x00\x00\x00") {
        return Err(AceError::UnknownMagic { offset: 0 });
    }

    if body.len() < 152 {
        return Err(AceError::Truncated(body.len()));
    }

    let options = read_u32_le(body, 4);
    let width = read_u32_le(body, 8);
    let height = read_u32_le(body, 12);
    let surface_format = read_u32_le(body, 16);
    let channel_count = read_u32_le(body, 20) as usize;
    // 128 bytes misc at [24..151] — skip

    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(AceError::InvalidDimensions { width, height });
    }

    // Channel descriptors — each is u64 size + u64 type (16 bytes)
    let channels_start = 152;
    let channels_end = channel_count
        .checked_mul(16)
        .and_then(|bytes| bytes.checked_add(channels_start))
        .ok_or(AceError::LimitExceeded {
            limit: maximum_bytes,
        })?;
    if body.len() < channels_end {
        return Err(AceError::Truncated(body.len()));
    }

    let mut channels = Vec::with_capacity(channel_count);
    for i in 0..channel_count {
        let base = channels_start + i * 16;
        let size = read_u64_le(body, base) as u8; // 1 or 8 (bpp)
        let kind = read_u64_le(body, base + 8); // CH_RED..CH_ALPHA
        if !matches!(size, 1 | 8) || !(CH_MASK..=CH_ALPHA).contains(&kind) {
            return Err(AceError::InvalidChannels);
        }
        channels.push((size, kind));
    }

    let has_mipmaps = (options & OPT_MIPMAPS) != 0;
    if has_mipmaps && (width != height || !width.is_power_of_two()) {
        return Err(AceError::InvalidDimensions { width, height });
    }
    let is_raw_data = (options & OPT_RAW_DATA) != 0;
    let image_count = if has_mipmaps {
        1 + f64::log2(width as f64) as usize
    } else {
        1
    };
    check_pixel_budget(width, height, image_count, maximum_bytes)?;

    let data_offset = channels_end;

    if is_raw_data {
        parse_or_raw_data(
            body,
            data_offset,
            width,
            height,
            surface_format,
            image_count,
            &channels,
        )
    } else {
        parse_or_structured(body, data_offset, width, height, &channels, image_count)
    }
}

/// RawData path: per-mip DXT blocks prefixed with an i32 length.
fn parse_or_raw_data(
    body: &[u8],
    data_offset: usize,
    width: u32,
    height: u32,
    surface_format: u32,
    image_count: usize,
    channels: &[(u8, u64)],
) -> Result<AceFile, AceError> {
    let format = match surface_format {
        0x12 => AceFormat::Dxt1,
        0x14 => AceFormat::Dxt3,
        0x16 => AceFormat::Dxt5,
        other => return Err(AceError::UnsupportedFormat(other)),
    };

    // Skip offset table (imageCount × i32)
    let after_table = data_offset + image_count * 4;

    if after_table > body.len() {
        return Err(AceError::Truncated(body.len()));
    }
    let mut pos = after_table;
    let mut compressed = &[][..];
    let mut mips = Vec::with_capacity(image_count);
    let mut compressed_mips = Vec::with_capacity(image_count);
    for level in 0..image_count {
        let mip_width = (width >> level).max(1);
        let mip_height = (height >> level).max(1);
        if mip_width >= 4 && mip_height >= 4 {
            let length_end = pos.checked_add(4).ok_or(AceError::Truncated(body.len()))?;
            if length_end > body.len() {
                return Err(AceError::Truncated(body.len()));
            }
            let length = read_u32_le(body, pos) as usize;
            if length == 0 {
                return Err(AceError::Truncated(body.len()));
            }
            let end = length_end
                .checked_add(length)
                .ok_or(AceError::Truncated(body.len()))?;
            compressed = body
                .get(length_end..end)
                .ok_or(AceError::Truncated(body.len()))?;
            pos = end;
        }
        // OR AceFile.Texture2DFromReader reuses the final 4×4 compressed block
        // for 2×2 and 1×1 levels, ignoring their legacy ARGB tail.
        let rgba = if compressed.is_empty() {
            vec![0xFF; mip_width as usize * mip_height as usize * 4]
        } else {
            decode_dxt(format, mip_width, mip_height, compressed)?
        };
        if !compressed.is_empty() {
            let size = dxt_format(format).compressed_size(mip_width as usize, mip_height as usize);
            compressed_mips.push(compressed[..size].to_vec());
        }
        mips.push(AceMipLevel {
            width: mip_width,
            height: mip_height,
            rgba,
        });
    }
    let mip0 = mips[0].rgba.clone();

    let alpha_bits = if channels.iter().any(|(_, k)| *k == CH_ALPHA) {
        8
    } else if channels.iter().any(|(_, k)| *k == CH_MASK) {
        1
    } else {
        0
    };

    Ok(AceFile {
        width,
        height,
        format,
        mips_count: image_count as u8,
        mip0,
        mips,
        compressed_mips,
        // DXT raw-data path has no explicit alpha/mask channels.
        has_mask_channel: false,
        alpha_bits,
    })
}

/// Structured path: channels packed sequentially, scanline by scanline.
///
/// Matches OR exactly:
/// ```csharp
/// for each mip: reader.ReadBytes(4 * height / 2^mip);  // skip offsets
/// for each mip:
///   for each y:
///     for each channel: read size data
///   assemble RGBA
/// ```
fn parse_or_structured(
    body: &[u8],
    data_offset: usize,
    width: u32,
    height: u32,
    channels: &[(u8, u64)],
    image_count: usize,
) -> Result<AceFile, AceError> {
    let w = width as usize;
    let h = height as usize;
    if [CH_RED, CH_GREEN, CH_BLUE]
        .iter()
        .any(|required| !channels.iter().any(|(_, kind)| kind == required))
    {
        return Err(AceError::InvalidChannels);
    }

    // Skip scanline offset tables for ALL mips
    let mut pos = data_offset;
    for i in 0..image_count {
        let mip_h = (h >> i).max(1);
        pos += 4 * mip_h;
    }
    if pos > body.len() {
        return Err(AceError::Truncated(body.len()));
    }

    // Read ALL mip levels (as OR does), assemble each into RGBA8.
    let mut mips: Vec<AceMipLevel> = Vec::with_capacity(image_count);
    let mut mip0 = vec![0u8; w * h * 4];

    for img_idx in 0..image_count {
        let mip_w = (w >> img_idx).max(1);
        let mip_h = (h >> img_idx).max(1);

        // Per-channel row buffers (indexed by channel kind 0..=7)
        let mut ch_buf: [Vec<u8>; 8] = Default::default();
        for (_, kind) in channels {
            let k = *kind as usize;
            if k < 8 {
                ch_buf[k] = vec![0xFFu8; mip_w];
            }
        }

        let mut mip_rgba = vec![0u8; mip_w * mip_h * 4];

        for y in 0..mip_h {
            for &(size, kind) in channels {
                let bytes_needed = if size == 1 {
                    mip_w.div_ceil(8)
                } else {
                    mip_w // 8 bpp: one byte per pixel
                };

                let slice = body
                    .get(pos..pos + bytes_needed)
                    .ok_or(AceError::Truncated(body.len()))?;
                pos += bytes_needed;

                let k = kind as usize;
                if k >= 8 {
                    continue;
                }

                if size == 1 {
                    // 1 bpp: MSB first
                    for (x, dst) in ch_buf[k].iter_mut().enumerate().take(mip_w) {
                        *dst = if slice
                            .get(x / 8)
                            .is_some_and(|&b| (b >> (7 - x % 8)) & 1 != 0)
                        {
                            0xFF
                        } else {
                            0
                        };
                    }
                } else {
                    // 8 bpp
                    let copy_len = slice.len().min(mip_w);
                    ch_buf[k][..copy_len].copy_from_slice(&slice[..copy_len]);
                }
            }

            let has_alpha = channels.iter().any(|(_, k)| *k == CH_ALPHA);
            let has_mask = channels.iter().any(|(_, k)| *k == CH_MASK);
            for (x, &red) in ch_buf[CH_RED as usize].iter().enumerate().take(mip_w) {
                let base = (y * mip_w + x) * 4;
                mip_rgba[base] = red;
                mip_rgba[base + 1] = ch_buf[CH_GREEN as usize][x];
                mip_rgba[base + 2] = ch_buf[CH_BLUE as usize][x];
                mip_rgba[base + 3] = if has_alpha {
                    ch_buf[CH_ALPHA as usize][x]
                } else if has_mask {
                    ch_buf[CH_MASK as usize][x]
                } else {
                    0xFF
                };
            }
        }

        if img_idx == 0 {
            mip0.clone_from(&mip_rgba);
        }
        mips.push(AceMipLevel {
            width: mip_w as u32,
            height: mip_h as u32,
            rgba: mip_rgba,
        });
    }

    let has_mask_channel = channels.iter().any(|(_, k)| *k == CH_MASK)
        && !channels.iter().any(|(_, k)| *k == CH_ALPHA);

    let alpha_bits = if channels.iter().any(|(_, k)| *k == CH_ALPHA) {
        8
    } else if channels.iter().any(|(_, k)| *k == CH_MASK) {
        1
    } else {
        0
    };

    Ok(AceFile {
        width,
        height,
        format: AceFormat::Rgba8,
        mips_count: image_count as u8,
        mip0,
        mips,
        compressed_mips: Vec::new(),
        has_mask_channel,
        alpha_bits,
    })
}

// ── Synthetic test-fixture body parser ───────────────────────────────────────

/// Parse the project-internal `@ACE` synthetic format used by test fixtures:
/// ```text
/// u32 width  u32 height  u32 format_id  u8 mip_count  u8 channels  u16 reserved  pixels…
/// ```
fn parse_synthetic_body(body: &[u8], maximum_bytes: usize) -> Result<AceFile, AceError> {
    if body.len() < 16 {
        return Err(AceError::Truncated(body.len()));
    }
    let width = read_u32_le(body, 0);
    let height = read_u32_le(body, 4);
    let format_id = read_u32_le(body, 8);
    let mip_count = body[12];

    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(AceError::InvalidDimensions { width, height });
    }
    check_pixel_budget(width, height, 1, maximum_bytes)?;

    let format = match format_id {
        0 => AceFormat::Rgba8,
        1 => AceFormat::Dxt1,
        2 => AceFormat::Dxt3,
        3 => AceFormat::Dxt5,
        other => return Err(AceError::UnsupportedFormat(other)),
    };

    let pixel_data = &body[16..];
    let mip0 = decode_dxt_or_rgba(format, width, height, pixel_data, body.len())?;

    Ok(AceFile {
        width,
        height,
        format,
        mips_count: mip_count.max(1),
        mip0: mip0.clone(),
        mips: vec![AceMipLevel {
            width,
            height,
            rgba: mip0,
        }],
        compressed_mips: if format == AceFormat::Rgba8 {
            Vec::new()
        } else {
            vec![
                pixel_data[..dxt_format(format).compressed_size(width as usize, height as usize)]
                    .to_vec(),
            ]
        },
        // Synthetic test format has no mask channel metadata.
        has_mask_channel: false,
        alpha_bits: 0,
    })
}

// ── Pixel decoders ────────────────────────────────────────────────────────────

fn decode_dxt_or_rgba(
    format: AceFormat,
    width: u32,
    height: u32,
    data: &[u8],
    total_len: usize,
) -> Result<Vec<u8>, AceError> {
    let w = width as usize;
    let h = height as usize;
    match format {
        AceFormat::Rgba8 => {
            let needed = w * h * 4;
            if data.len() < needed {
                return Err(AceError::Truncated(total_len));
            }
            Ok(data[..needed].to_vec())
        }
        _ => decode_dxt(format, width, height, data),
    }
}

fn decode_dxt(
    format: AceFormat,
    width: u32,
    height: u32,
    data: &[u8],
) -> Result<Vec<u8>, AceError> {
    let tf = dxt_format(format);
    let w = width as usize;
    let h = height as usize;
    let needed = tf.compressed_size(w, h);
    if data.len() < needed {
        return Err(AceError::Truncated(data.len()));
    }
    let mut out = vec![0u8; w * h * 4];
    tf.decompress(&data[..needed], w, h, &mut out);
    Ok(out)
}

fn dxt_format(format: AceFormat) -> texpresso::Format {
    use texpresso::Format as TF;
    match format {
        AceFormat::Dxt1 => TF::Bc1,
        AceFormat::Dxt3 => TF::Bc2,
        AceFormat::Dxt5 => TF::Bc3,
        AceFormat::Rgba8 => unreachable!(),
    }
}

// ── ZLIB decompression ────────────────────────────────────────────────────────

fn zlib_decompress(bytes: &[u8], maximum_bytes: usize) -> Result<Vec<u8>, AceError> {
    let decoder = flate2::read::ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    decoder
        .take((maximum_bytes as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| AceError::Decompress(e.to_string()))?;
    if out.len() > maximum_bytes {
        return Err(AceError::LimitExceeded {
            limit: maximum_bytes,
        });
    }
    Ok(out)
}

fn check_pixel_budget(
    width: u32,
    height: u32,
    levels: usize,
    limit: usize,
) -> Result<(), AceError> {
    let pixels = |level: usize| {
        ((width >> level).max(1) as usize)
            .checked_mul((height >> level).max(1) as usize)
            .and_then(|n| n.checked_mul(4))
    };
    // mip0 is retained separately from the mip chain.
    let total = (0..levels).fold(pixels(0), |sum, level| {
        sum.and_then(|s| pixels(level).and_then(|n| s.checked_add(n)))
    });
    if total.is_none_or(|n| n > limit) {
        return Err(AceError::LimitExceeded { limit });
    }
    Ok(())
}

// ── Little-endian helpers ─────────────────────────────────────────────────────

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64_le(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

// ── Test fixtures helper ──────────────────────────────────────────────────────

/// Write a minimal `@ACE` synthetic file for tests.
///
/// `pixels` is RGBA8 data for all width × height pixels.
#[cfg(test)]
pub fn write_synthetic_ace(path: &std::path::Path, pixels: &[u8]) {
    let side = (pixels.len() / 4).isqrt() as u32;
    let mut bytes = ACE_MAGIC.to_vec();
    bytes.extend_from_slice(&side.to_le_bytes()); // width
    bytes.extend_from_slice(&side.to_le_bytes()); // height
    bytes.extend_from_slice(&0u32.to_le_bytes()); // format = RGBA8
    bytes.push(1); // mip count
    bytes.push(4); // channels
    bytes.extend_from_slice(&[0, 0]); // reserved
    bytes.extend_from_slice(pixels);
    std::fs::write(path, &bytes).unwrap();
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_structured_channels_and_rows_return_errors_instead_of_panicking() {
        let crash = include_bytes!("../tests/fixtures/fuzz-missing-green.ace");
        assert!(matches!(
            AceFile::read_bytes(crash),
            Err(AceError::InvalidChannels)
        ));
        let mut body = vec![0; 152];
        for (offset, value) in [(0, 1u32), (8, 1), (12, 1), (20, 3)] {
            body[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        for kind in [CH_RED, CH_GREEN, CH_BLUE] {
            body.extend(8u64.to_le_bytes());
            body.extend(kind.to_le_bytes());
        }
        body.extend([0; 4]);
        body.extend([10, 20, 30]);
        let wrap = |body: &[u8]| [b"SIMISA@@@@@@@@@@".as_slice(), body].concat();
        assert_eq!(
            AceFile::read_bytes(&wrap(&body)).unwrap().mip0,
            [10, 20, 30, 255]
        );
        assert!(matches!(
            AceFile::read_bytes(&wrap(&body[..body.len() - 1])),
            Err(AceError::Truncated(_))
        ));
        let mut invalid = body.clone();
        invalid[152..160].copy_from_slice(&7u64.to_le_bytes());
        assert!(matches!(
            AceFile::read_bytes(&wrap(&invalid)),
            Err(AceError::InvalidChannels)
        ));
        invalid[152..160].copy_from_slice(&8u64.to_le_bytes());
        invalid[160..168].copy_from_slice(&99u64.to_le_bytes());
        assert!(matches!(
            AceFile::read_bytes(&wrap(&invalid)),
            Err(AceError::InvalidChannels)
        ));
    }

    fn raw_dxt_mips_body() -> Vec<u8> {
        let mut body = vec![0; 152];
        for (offset, value) in [
            (0, 1u32),
            (4, OPT_MIPMAPS | OPT_RAW_DATA),
            (8, 8),
            (12, 8),
            (16, 0x12),
        ] {
            body[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        body.extend_from_slice(&[0; 16]); // Four mip offsets, ignored by OR.
        let red_block = [0x00, 0xf8, 0, 0, 0, 0, 0, 0];
        let green_block = [0xe0, 0x07, 0, 0, 0, 0, 0, 0];
        body.extend_from_slice(&32u32.to_le_bytes());
        for _ in 0..4 {
            body.extend_from_slice(&red_block);
        }
        body.extend_from_slice(&8u32.to_le_bytes());
        body.extend_from_slice(&green_block);
        body.extend_from_slice(&[0, 0, 255, 255].repeat(5)); // Legacy ARGB tail is ignored.
        body
    }

    #[test]
    fn raw_dxt_preserves_authored_mips_and_or_small_level_reuse() {
        let ace = parse_or_body(&raw_dxt_mips_body(), DEFAULT_ACE_LIMIT).expect("DXT mip chain");
        assert_eq!(ace.mips_count, 4);
        assert_eq!(
            ace.mips
                .iter()
                .map(|m| (m.width, m.height))
                .collect::<Vec<_>>(),
            vec![(8, 8), (4, 4), (2, 2), (1, 1)]
        );
        assert_eq!(&ace.mip0[..4], &[255, 0, 0, 255]);
        for mip in &ace.mips[1..] {
            assert!(
                mip.rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| *p == [0, 255, 0, 255])
            );
        }
    }

    #[test]
    fn raw_dxt_rejects_a_truncated_lower_mip() {
        let mut body = raw_dxt_mips_body();
        body.truncate(152 + 16 + 4 + 32 + 4 + 3);
        assert!(matches!(
            parse_or_body(&body, DEFAULT_ACE_LIMIT),
            Err(AceError::Truncated(_))
        ));
    }

    #[test]
    fn mipmapped_dimensions_match_openrails_validation() {
        let mut body = raw_dxt_mips_body();
        body[12..16].copy_from_slice(&4u32.to_le_bytes());
        assert!(matches!(
            parse_or_body(&body, DEFAULT_ACE_LIMIT),
            Err(AceError::InvalidDimensions { .. })
        ));
    }

    #[test]
    fn rgba8_roundtrips_known_pixels() {
        let mut bytes = ACE_MAGIC.to_vec();
        bytes.extend_from_slice(&1u32.to_le_bytes()); // width
        bytes.extend_from_slice(&1u32.to_le_bytes()); // height
        bytes.extend_from_slice(&0u32.to_le_bytes()); // format = RGBA8
        bytes.push(1); // mip count
        bytes.push(4); // channels
        bytes.extend_from_slice(&[0, 0]); // reserved
        bytes.extend_from_slice(&[0xFF, 0x00, 0x00, 0xFF]); // RGBA red

        let ace = AceFile::read_bytes(&bytes).expect("decode rgba8");
        assert_eq!(ace.width, 1);
        assert_eq!(ace.height, 1);
        assert_eq!(ace.format, AceFormat::Rgba8);
        assert_eq!(ace.mip0, vec![0xFF, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn unknown_magic_fails() {
        let bytes = b"NOPENOPE\x00\x00\x00\x00\x00\x00\x00\x00";
        assert!(matches!(
            AceFile::read_bytes(bytes),
            Err(AceError::UnknownMagic { .. })
        ));
    }

    #[test]
    fn unsupported_format_fails() {
        let mut bytes = ACE_MAGIC.to_vec();
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&99u32.to_le_bytes()); // bogus format
        bytes.push(1);
        bytes.push(4);
        bytes.extend_from_slice(&[0, 0]);
        assert!(matches!(
            AceFile::read_bytes(&bytes),
            Err(AceError::UnsupportedFormat(99))
        ));
    }

    /// Verify that a real Chiltern ACE (SIMISA@F compressed, structured channels)
    /// decodes to the expected dimensions without panicking.
    #[test]
    #[ignore = "requires OPENRAILSRS_PRIVATE_VISUALS with the original Pullman"]
    fn decode_chiltern_simisa_f_ace() {
        let path = std::path::PathBuf::from(
            std::env::var_os("OPENRAILSRS_PRIVATE_VISUALS").expect("private visual archive"),
        )
        .join("examples/chiltern/trains/RF_Blue_Pullman/TEXTURES/bp01.ace");
        let ace = read_ace(&path).expect("decode bp01.ace");
        assert_eq!(ace.width, 1024);
        assert_eq!(ace.height, 1024);
        assert_eq!(ace.format, AceFormat::Rgba8);
        assert_eq!(ace.mip0.len(), 1024 * 1024 * 4);
        // The first pixel should be valid (not all zeroes for a real texture)
        assert!(
            ace.mip0.iter().any(|&b| b != 0),
            "mip0 should have non-zero pixels"
        );
    }
}
