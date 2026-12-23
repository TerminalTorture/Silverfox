//! Bounded photo and sensor input validation, preallocation guards, core linear/ICC decode, and working resize.

use crate::sensor;
use crate::protocol::{EngineError, ErrorCode};
use image::{ImageDecoder, ImageError, ImageFormat, ImageReader, Limits};
use silverfox_core::Photo;
use std::{
    fs::{self, File},
    io::{Cursor, Read},
    path::Path,
};

pub const MAX_ENCODED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_DIM_PX: u32 = 16_384;
pub const MAX_PIXELS: u64 = 64_000_000;
pub const WORKING_LONG_EDGE: usize = 1024;
// Separate the codec's internal allocation budget from its caller-owned
// output raster. Opaque RGB16 PNG is the widest supported output format.
const MAX_CODEC_BYTES: u64 = 80 * 1024 * 1024;
const MAX_RASTER_BYTES: u64 = MAX_PIXELS * 6;

// Separate from raster limits. The PNG decoder inflates iCCP during construction,
// before Photo::from_decoder asks for a copy of the profile.
const MAX_METADATA_BYTES: usize = 4 * 1024 * 1024;
const MAX_ANCILLARY_CHUNKS: usize = 1024;

pub struct LoadedInput {
    pub source_width: usize,
    pub source_height: usize,
    pub working: Photo,
}

fn read_input(input: &Path) -> Result<Vec<u8>, EngineError> {
    if input.as_os_str().is_empty() {
        return Err(EngineError::new(
            ErrorCode::Input,
            "input path must not be empty",
        ));
    }

    let meta = fs::metadata(input).map_err(|_| {
        EngineError::new(ErrorCode::Input, "input file does not exist or is unreadable")
    })?;
    if !meta.is_file() {
        return Err(EngineError::new(
            ErrorCode::Input,
            "input path is not a regular file",
        ));
    }
    if meta.len() == 0 {
        return Err(EngineError::new(ErrorCode::Input, "input file is empty"));
    }
    let mut file = File::open(input)
        .map_err(|_| EngineError::new(ErrorCode::Input, "failed to open input file"))?;
    let mut head = [0; 4];
    let n = meta.len().min(4) as usize;
    file.read_exact(&mut head[..n]).map_err(|_| EngineError::new(ErrorCode::Input, "failed to read input header"))?;
    let raw = sensor::is_tiff(&head);
    let cap = if raw { sensor::MAX_BYTES } else { MAX_ENCODED_BYTES };
    let limit = || EngineError::new(ErrorCode::Limit, if raw {
        "RAW exceeds 96 MiB encoded size limit"
    } else {
        "input file exceeds 64 MiB encoded size limit"
    });
    if meta.len() > cap { return Err(limit()); }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    bytes.extend_from_slice(&head[..n]);
    file.take(cap + 1 - n as u64).read_to_end(&mut bytes)
        .map_err(|_| EngineError::new(ErrorCode::Input, "failed to read input file"))?;
    if bytes.len() as u64 > cap { return Err(limit()); }
    Ok(bytes)
}

fn decoder(bytes: Vec<u8>) -> Result<impl ImageDecoder, EngineError> {
    let format = sniff_jpeg_or_png(&bytes)?;
    if format == ImageFormat::Png {
        prescan_png(&bytes)?;
    } else if !has_jpeg_end(&bytes)? {
        // BitmapFactory may return a partial image on truncated JPEG streams.
        return Err(EngineError::new(ErrorCode::Decode, "incomplete JPEG"));
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIM_PX);
    limits.max_image_height = Some(MAX_DIM_PX);
    limits.max_alloc = Some(MAX_CODEC_BYTES);

    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);

    let dec = reader.into_decoder().map_err(classify_image_error)?;
    let (w, h) = dec.dimensions();
    validate_dimensions(w, h)?;
    if dec.color_type().has_alpha() {
        return Err(EngineError::new(
            ErrorCode::Input,
            "transparent images are not supported",
        ));
    }
    if dec.total_bytes() > MAX_RASTER_BYTES {
        return Err(EngineError::new(ErrorCode::Limit, "decoded image exceeds raster limit"));
    }
    Ok(dec)
}

/// Inspect metadata without decoding pixels. Keep the v1 oversized flag for
/// older clients. Every accepted header is eligible for full export.
pub fn inspect_input(input: &Path) -> Result<String, EngineError> {
    let bytes = read_input(input)?;
    if sensor::is_tiff(&bytes) {
        let raw = sensor::inspect(bytes)?;
        return Ok(serde_json::json!({
            "v": 1, "ok": true, "width": raw.width, "height": raw.height,
            "orientation": raw.orientation, "sensor": raw.format, "oversized": false,
        }).to_string());
    }
    let mut dec = decoder(bytes)?;
    let (width, height) = dec.dimensions();
    let orientation = dec.orientation().map_err(classify_image_error)?.to_exif();
    Ok(serde_json::json!({
        "v": 1, "ok": true, "width": width, "height": height, "orientation": orientation,
        "oversized": false,
    }).to_string())
}

pub fn load_bounded_photo(input: &Path, full_resolution: bool, smaller_raw: bool) -> Result<LoadedInput, EngineError> {
    let bytes = read_input(input)?;
    let (source, source_width, source_height) = if sensor::is_tiff(&bytes) {
        let raw = sensor::inspect(bytes)?;
        let mut factor = if smaller_raw { 2 } else { 1 };
        let edge = if full_resolution { 4096 } else { 2048 };
        if smaller_raw || !full_resolution {
            let sampled_edge = if full_resolution { raw.width.max(raw.height) } else { raw.raster_long_edge() };
            while sampled_edge > edge * factor { factor *= 2; }
        }
        let (w, h) = if raw.orientation >= 5 { (raw.height, raw.width) } else { (raw.width, raw.height) };
        let photo = raw.decode(factor)?;
        let (w, h) = if full_resolution { (photo.w, photo.h) } else { (w, h) };
        (photo, w, h)
    } else {
        if smaller_raw {
            return Err(EngineError::new(ErrorCode::BadRequest, "smallerRaw requires a sensor input"));
        }
        let photo = Photo::from_decoder(decoder(bytes)?).map_err(classify_image_error)?;
        let (w,h) = (photo.w, photo.h);
        (photo,w,h)
    };
    let working = if full_resolution || source.w.max(source.h) <= WORKING_LONG_EDGE {
        source
    } else {
        source.resized(WORKING_LONG_EDGE)
    };

    Ok(LoadedInput {
        source_width,
        source_height,
        working,
    })
}

// Walk only the capped encoded slice. Length-delimited segments (notably EXIF
// thumbnails) may contain entire JPEGs. Ignore trailers after the outer EOI.
fn has_jpeg_end(bytes: &[u8]) -> Result<bool, EngineError> {
    let mut remaining = MAX_METADATA_BYTES;
    let Some(mut data) = bytes.strip_prefix(&[0xff, 0xd8]) else {
        return Ok(false);
    };
    let mut in_scan = false;
    let mut saw_scan = false;
    loop {
        if in_scan {
            let Some(next) = data.iter().position(|&byte| byte == 0xff) else {
                return Ok(false);
            };
            data = &data[next..];
        }
        if data.first() != Some(&0xff) {
            return Ok(false);
        }
        while data.first() == Some(&0xff) {
            data = &data[1..]; // marker prefix and optional fill bytes
        }
        let Some((&marker, rest)) = data.split_first() else {
            return Ok(false);
        };
        data = rest;
        match marker {
            0xd9 => return Ok(saw_scan),
            0x00 | 0xd0..=0xd7 if in_scan => continue, // stuffed FF or restart
            0x00 | 0xd0..=0xd8 => return Ok(false),
            0x01 => continue, // standalone TEM
            _ => {}
        }
        let [hi, lo, ..] = *data else {
            return Ok(false);
        };
        let length = u16::from_be_bytes([hi, lo]) as usize;
        if length < 2 || length > data.len() {
            return Ok(false);
        }
        if marker == 0xe2 {
            if let Some(icc) = data[2..length].strip_prefix(b"ICC_PROFILE\0") {
                // APP2 profiles are split across numbered segments, without compression.
                remaining = remaining.checked_sub(icc.len().saturating_sub(2)).ok_or_else(metadata_limit)?;
            }
        }
        data = &data[length..];
        // Between progressive scans, parse tables and subsequent SOS headers.
        // DNL may appear within a scan without ending entropy-coded data.
        in_scan = marker == 0xda || (in_scan && marker == 0xdc);
        saw_scan |= in_scan;
    }
}

fn sniff_jpeg_or_png(bytes: &[u8]) -> Result<ImageFormat, EngineError> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Ok(ImageFormat::Jpeg);
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return Ok(ImageFormat::Png);
    }
    Err(EngineError::new(
        ErrorCode::Input,
        "expected JPEG, opaque PNG or a supported camera RAW",
    ))
}

fn validate_dimensions(w: u32, h: u32) -> Result<(), EngineError> {
    if w == 0 || h == 0 {
        return Err(EngineError::new(
            ErrorCode::Decode,
            "image has zero width or height",
        ));
    }
    if w > MAX_DIM_PX || h > MAX_DIM_PX {
        return Err(EngineError::new(
            ErrorCode::Limit,
            "image dimension exceeds 16384 px limit",
        ));
    }
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(EngineError::new(
            ErrorCode::Limit,
            "image exceeds 64 MP limit",
        ));
    }
    Ok(())
}

fn metadata_limit() -> EngineError {
    EngineError::new(ErrorCode::Limit, "image metadata exceeds safety limits")
}

// Use the same bounded zlib implementation as png. Check every compressed
// stream against one shared allowance, and leave the original bytes intact.
fn charge_png_metadata(kind: &[u8], data: &[u8], remaining: &mut usize) -> Result<(), EngineError> {
    fn invalid() -> EngineError {
        EngineError::new(ErrorCode::Decode, "invalid compressed PNG metadata")
    }
    fn after_nul(data: &[u8]) -> Result<&[u8], EngineError> {
        let end = data.iter().position(|&b| b == 0).ok_or_else(invalid)?;
        Ok(&data[end + 1..])
    }

    let fields = after_nul(data)?;
    let keyword_len = data.len() - fields.len() - 1;
    if !(1..=79).contains(&keyword_len) {
        return Err(invalid());
    }
    let compressed = if kind == b"iTXt" {
        match fields {
            [0, _, ..] => return Ok(()), // uncompressed text
            [1, 0, rest @ ..] => after_nul(after_nul(rest)?)?, // language and translated keyword
            _ => return Err(invalid()),
        }
    } else {
        fields.strip_prefix(&[0]).ok_or_else(invalid)?
    };
    // One extra byte distinguishes an exact fit from a longer stream.
    let decoded = fdeflate::decompress_to_vec_bounded(compressed, *remaining + 1)
        .map_err(|err| match err {
            fdeflate::BoundedDecompressionError::OutputTooLarge { .. } => metadata_limit(),
            _ => invalid(),
        })?;
    *remaining = remaining.checked_sub(decoded.len()).ok_or_else(metadata_limit)?;
    Ok(())
}

/// Inspect PNG chunks before any pixel buffer allocation to enforce dimensions, reject APNG, and reject alpha/tRNS.
fn prescan_png(bytes: &[u8]) -> Result<(), EngineError> {
    let mut offset = 8usize;
    let mut saw_ihdr = false;
    let mut remaining = MAX_METADATA_BYTES;
    let mut ancillary_count = 0;

    while offset < bytes.len() {
        if bytes.len() - offset < 12 {
            return Err(EngineError::new(
                ErrorCode::Decode,
                "truncated PNG chunk header",
            ));
        }
        let len = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let kind = &bytes[offset + 4..offset + 8];
        let data_start = offset + 8;
        let Some(data_end) = data_start.checked_add(len) else {
            return Err(EngineError::new(
                ErrorCode::Decode,
                "invalid PNG chunk length",
            ));
        };
        let Some(next_offset) = data_end.checked_add(4) else {
            return Err(EngineError::new(
                ErrorCode::Decode,
                "invalid PNG chunk length",
            ));
        };
        if next_offset > bytes.len() {
            return Err(EngineError::new(
                ErrorCode::Decode,
                "truncated PNG chunk payload",
            ));
        }

        if !saw_ihdr {
            if kind != b"IHDR" || len != 13 {
                return Err(EngineError::new(
                    ErrorCode::Decode,
                    "missing or malformed PNG IHDR chunk",
                ));
            }
            let w = u32::from_be_bytes([
                bytes[data_start],
                bytes[data_start + 1],
                bytes[data_start + 2],
                bytes[data_start + 3],
            ]);
            let h = u32::from_be_bytes([
                bytes[data_start + 4],
                bytes[data_start + 5],
                bytes[data_start + 6],
                bytes[data_start + 7],
            ]);
            let color_type = bytes[data_start + 9];
            validate_dimensions(w, h)?;
            match color_type {
                0 | 2 | 3 => {}
                4 | 6 => {
                    return Err(EngineError::new(
                        ErrorCode::Input,
                        "transparent images are not supported",
                    ));
                }
                _ => {
                    return Err(EngineError::new(
                        ErrorCode::Decode,
                        "invalid PNG color type",
                    ));
                }
            }
            saw_ihdr = true;
        } else {
            if kind[0].is_ascii_lowercase() {
                ancillary_count += 1;
                if ancillary_count > MAX_ANCILLARY_CHUNKS {
                    return Err(metadata_limit());
                }
            }
            match kind {
                b"iCCP" | b"zTXt" | b"iTXt" => {
                    charge_png_metadata(kind, &bytes[data_start..data_end], &mut remaining)?;
                }
                b"acTL" | b"fcTL" | b"fdAT" => {
                    return Err(EngineError::new(
                        ErrorCode::Input,
                        "animated images are not supported",
                    ));
                }
                b"tRNS" => {
                    return Err(EngineError::new(
                        ErrorCode::Input,
                        "transparent images are not supported",
                    ));
                }
                b"IEND" if len == 0 => return Ok(()),
                b"IHDR" => return Err(EngineError::new(ErrorCode::Decode, "duplicate PNG header")),
                _ => {}
            }
        }
        offset = next_offset;
    }

    Err(EngineError::new(ErrorCode::Decode, "incomplete PNG"))
}

fn classify_image_error(err: ImageError) -> EngineError {
    match err {
        ImageError::Limits(_) => EngineError::new(
            ErrorCode::Limit,
            "image exceeds dimension or memory limits",
        ),
        ImageError::Unsupported(_) => EngineError::new(
            ErrorCode::Decode,
            "unsupported image encoding features",
        ),
        _ => EngineError::new(ErrorCode::Decode, "failed to decode input image"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::{jpeg::JpegEncoder, png::PngEncoder}};

    #[test]
    fn png_profile_is_preserved_and_bounded_before_probe_or_render() {
        use silverfox_core::{bake::Space, export::icc};
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("tagged.png");
        for profile in [icc(Space::DisplayP3), vec![0; MAX_METADATA_BYTES + 1]] {
            let mut bytes = Vec::new();
            let mut encoder = PngEncoder::new(&mut bytes);
            encoder.set_icc_profile(profile.clone()).unwrap();
            encoder.write_image(&[20, 80, 100], 1, 1, ExtendedColorType::Rgb8).unwrap();
            assert!(bytes.len() < MAX_ENCODED_BYTES as usize);
            fs::write(&file, bytes).unwrap();
            if profile.len() > MAX_METADATA_BYTES {
                assert_eq!(decoder(read_input(&file).unwrap()).err().unwrap().code, ErrorCode::Limit);
            } else {
                let mut dec = decoder(read_input(&file).unwrap()).unwrap();
                assert_eq!(dec.icc_profile().unwrap().unwrap(), profile);
            }
        }
    }

    #[test]
    fn compressed_png_metadata_shares_a_budget() {
        let mut left = 64;
        for (kind, header) in [(b"zTXt", &b"note\0\0"[..]), (b"iTXt", b"note\0\x01\0en\0name\0")] {
            let mut chunk = header.to_vec();
            chunk.extend(fdeflate::compress_to_vec(&[0; 32]));
            charge_png_metadata(kind, &chunk, &mut left).unwrap();
        }
        assert_eq!(left, 0);
        let mut profile = b"icc\0\0".to_vec();
        profile.extend(fdeflate::compress_to_vec(&[0; 1024]));
        assert_eq!(charge_png_metadata(b"iCCP", &profile, &mut left).unwrap_err().code, ErrorCode::Limit);
        for data in [&b"nosplit"[..], b"x\0", b"x\0\x01", b"x\0\0bad"] {
            assert!(charge_png_metadata(b"iCCP", data, &mut left).is_err());
        }
        assert!(charge_png_metadata(b"iTXt", b"x\0\x01\0en\0", &mut left).is_err());
    }

    #[test]
    fn jpeg_icc_limit_counts_all_segments() {
        let mut bytes = vec![0xff, 0xd8];
        for index in 1..=65 {
            bytes.extend_from_slice(b"\xff\xe2\xff\xffICC_PROFILE\0");
            bytes.extend_from_slice(&[index, 65]);
            bytes.resize(bytes.len() + 65535 - 16, 0);
        }
        bytes.extend_from_slice(&[0xff, 0xda, 0, 2, 0xff, 0xd9]);
        assert_eq!(has_jpeg_end(&bytes).unwrap_err().code, ErrorCode::Limit);
    }

    #[test]
    fn probe_and_render_share_one_raster_limit() {
        for (w, h) in [(6720, 4480), (4480, 6720), (16384, 12), (8000, 8000)] {
            assert!(validate_dimensions(w, h).is_ok());
        }
        for (w, h) in [(0, 12), (16385, 1), (1, 16385), (8000, 8001), (u32::MAX, u32::MAX)] {
            assert!(validate_dimensions(w, h).is_err());
        }
        assert_eq!(MAX_RASTER_BYTES, 8000 * 8000 * 6);
    }

    #[test]
    fn full_jpeg_decode_accepts_max_axis_and_more_than_twenty_mib() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("wide.jpg");
        let mut bytes = Vec::new();
        JpegEncoder::new(&mut bytes)
            .write_image(&vec![70; 16384 * 2 * 3], 16384, 2, ExtendedColorType::Rgb8)
            .unwrap();
        fs::write(&file, bytes).unwrap();
        // A bounded trailer exercises encoded-file handling without a large raster.
        fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(20 * 1024 * 1024 + 1).unwrap();
        let loaded = load_bounded_photo(&file, true, false).unwrap();
        assert_eq!((loaded.working.w, loaded.working.h), (16384, 2));
        assert_eq!(fs::metadata(&file).unwrap().len(), 20 * 1024 * 1024 + 1);
    }

    #[test]
    fn camera_header_above_old_raster_limit_needs_no_pixel_allocation() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("camera.jpg");
        let mut bytes = Vec::new();
        JpegEncoder::new(&mut bytes).write_image(&[0; 3], 1, 1, ExtendedColorType::Rgb8).unwrap();
        // Change only SOF0 dimensions. This is a header fixture, never a render.
        let sof = bytes.windows(2).position(|m| m == [0xff, 0xc0]).unwrap();
        bytes[sof + 5..sof + 7].copy_from_slice(&4480u16.to_be_bytes());
        bytes[sof + 7..sof + 9].copy_from_slice(&6720u16.to_be_bytes());
        fs::write(&file, bytes).unwrap();
        let header: serde_json::Value = serde_json::from_str(&inspect_input(&file).unwrap()).unwrap();
        assert_eq!(header["width"], 6720);
        assert_eq!(header["height"], 4480);
        assert_eq!(header["oversized"], false);
        assert_eq!(decoder(read_input(&file).unwrap()).unwrap().total_bytes(), 6720 * 4480 * 3);
    }

    #[test]
    fn jpeg_thumbnail_cannot_terminate_the_main_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("camera.jpg");
        let mut thumbnail = Vec::new();
        JpegEncoder::new(&mut thumbnail)
            .write_image(&[80; 3], 1, 1, ExtendedColorType::Rgb8)
            .unwrap();
        // TIFF IFD0 links to IFD1, whose JPEGInterchangeFormat points to byte 44.
        let mut exif = vec![
            73, 73, 42, 0, 8, 0, 0, 0, 0, 0, 14, 0, 0, 0, 2, 0,
            1, 2, 4, 0, 1, 0, 0, 0, 44, 0, 0, 0, 2, 2, 4, 0, 1, 0, 0, 0,
        ];
        exif.extend_from_slice(&(thumbnail.len() as u32).to_le_bytes());
        exif.extend_from_slice(&[0; 4]);
        exif.extend_from_slice(&thumbnail);
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new(&mut bytes);
        encoder.set_exif_metadata(exif).unwrap();
        encoder.write_image(&[120; 16 * 16 * 3], 16, 16, ExtendedColorType::Rgb8).unwrap();
        fs::write(&file, &bytes).unwrap();
        assert!(inspect_input(&file).is_ok());
        bytes.truncate(bytes.len() - 2);
        assert!(bytes.windows(2).any(|pair| pair == [0xff, 0xd9]));
        fs::write(&file, bytes).unwrap();
        assert!(inspect_input(&file).is_err());
    }

    #[test]
    fn jpeg_marker_boundaries_and_multiple_scans() {
        let data = [
            0xff, 0xd8, 0xff, 0xda, 0, 8, 1, 1, 0, 0, 0, 0,
            0x12, 0xff, 0x00, 0xd9, 0xff, 0xd3, 0x34,
            0xff, 0xc4, 0, 4, 0xff, 0xd9, // embedded marker between scans
            0xff, 0xda, 0, 8, 1, 1, 0, 1, 63, 0,
            0x56, 0xff, 0xff, 0xd9, 0x78,
        ];
        for end in 0..data.len() - 1 {
            assert!(!has_jpeg_end(&data[..end]).unwrap());
        }
        assert!(has_jpeg_end(&data).unwrap());
        for length in [0, 1, 9, 255] {
            assert!(!has_jpeg_end(&[0xff, 0xd8, 0xff, 0xda, 0, length, 0xff, 0xd9]).unwrap());
        }
    }

    #[test]
    fn probe_reads_exif_and_rejects_truncation_in_both_formats() {
        let tmp = tempfile::tempdir().unwrap();
        // Little-endian TIFF, orientation 7 (transverse).
        let exif = vec![
            73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0,
        ];
        for png in [false, true] {
            let file = tmp.path().join(if png { "source.png" } else { "source.jpg" });
            let mut bytes = Vec::new();
            let pixels = vec![120; 100 * 50 * 3];
            if png {
                let mut encoder = PngEncoder::new(&mut bytes);
                encoder.set_exif_metadata(exif.clone()).unwrap();
                encoder.write_image(&pixels, 100, 50, ExtendedColorType::Rgb8).unwrap();
            } else {
                let mut encoder = JpegEncoder::new(&mut bytes);
                encoder.set_exif_metadata(exif.clone()).unwrap();
                encoder.write_image(&pixels, 100, 50, ExtendedColorType::Rgb8).unwrap();
            }
            fs::write(&file, &bytes).unwrap();
            let header: serde_json::Value = serde_json::from_str(&inspect_input(&file).unwrap()).unwrap();
            assert_eq!(header["orientation"], 7);
            assert_eq!(header["width"], 100);
            assert_eq!(header["height"], 50);
            assert_eq!(header["oversized"], false);
            fs::write(&file, &bytes[..bytes.len() - 2]).unwrap();
            assert!(inspect_input(&file).is_err());
        }
    }
}
