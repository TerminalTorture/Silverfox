//! Bound supported TIFF-based sensor layouts before handing the same immutable
//! bytes to the corresponding rawler decoder.
use crate::protocol::{EngineError, ErrorCode};
use rawler::{
    RawImage,
    decoders::{
        Decoder, FormatHint, RawDecodeParams, arw::ArwDecoder, dng::DngDecoder, nef::NefDecoder,
        pef::PefDecoder,
    },
    decompressors::ljpeg::LjpegDecompressor,
    formats::tiff::GenericTiffReader,
    rawimage::RawPhotometricInterpretation,
    rawsource::RawSource,
};
use silverfox_core::{Photo, photo::develop_sensor};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const MAX_BYTES: u64 = 96 * 1024 * 1024;
const MAX_METADATA: usize = 4 * 1024 * 1024;
const MAX_IFDS: usize = 16;
const MAX_STRIPS: usize = 4096;

type Result<T> = std::result::Result<T, EngineError>;
fn invalid() -> EngineError {
    EngineError::new(ErrorCode::Input, "Invalid or unsupported camera RAW layout")
}
fn require(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}

pub fn is_tiff(bytes: &[u8]) -> bool {
    bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*")
}

#[derive(Clone, Copy)]
enum Order {
    Little,
    Big,
}
impl Order {
    fn from_tiff(bytes: &[u8]) -> Result<Self> {
        match bytes.get(..4) {
            Some(b"II*\0") => Ok(Self::Little),
            Some(b"MM\0*") => Ok(Self::Big),
            _ => Err(invalid()),
        }
    }

    fn word(self, data: &[u8], pos: usize) -> Result<usize> {
        let word = data
            .get(pos..pos + 2)
            .ok_or_else(invalid)?
            .try_into()
            .unwrap();
        Ok(match self {
            Self::Little => u16::from_le_bytes(word),
            Self::Big => u16::from_be_bytes(word),
        } as usize)
    }

    fn long(self, data: &[u8], pos: usize) -> Result<usize> {
        let word = data
            .get(pos..pos + 4)
            .ok_or_else(invalid)?
            .try_into()
            .unwrap();
        Ok(match self {
            Self::Little => u32::from_le_bytes(word),
            Self::Big => u32::from_be_bytes(word),
        } as usize)
    }
}

#[derive(Clone, Copy)]
struct Field<'a> {
    order: Order,
    kind: usize,
    count: usize,
    offset: usize,
    data: &'a [u8],
}
impl Field<'_> {
    fn number(self, index: usize) -> Result<usize> {
        match self.kind {
            1 => self
                .data
                .get(index)
                .copied()
                .map(usize::from)
                .ok_or_else(invalid),
            3 => self.order.word(self.data, 2 * index),
            4 => self.order.long(self.data, 4 * index),
            _ => Err(invalid()),
        }
    }
}
struct Directory<'a>(BTreeMap<usize, Field<'a>>);
impl<'a> Directory<'a> {
    fn has(&self, tag: usize) -> bool {
        self.0.contains_key(&tag)
    }
    fn field(&self, tag: usize) -> Result<Field<'a>> {
        self.0.get(&tag).copied().ok_or_else(invalid)
    }
    fn values<const N: usize>(&self, tag: usize) -> Result<[usize; N]> {
        let f = self.field(tag)?;
        require(f.count == N)?;
        let mut v = [0; N];
        for (i, n) in v.iter_mut().enumerate() {
            *n = f.number(i)?;
        }
        Ok(v)
    }
    fn one(&self, tag: usize) -> Result<usize> {
        Ok(self.values::<1>(tag)?[0])
    }
    fn optional(&self, tag: usize, default: usize) -> Result<usize> {
        if self.has(tag) {
            self.one(tag)
        } else {
            Ok(default)
        }
    }
}

// All offsets/counts are u32 or smaller on the supported 64-bit targets.
// Charge even aliased values separately, as rawler allocates a copy per entry.
fn directory<'a>(
    bytes: &'a [u8],
    pos: usize,
    base: usize,
    order: Order,
    budget: &mut usize,
) -> Result<(Directory<'a>, usize)> {
    let n = order.word(bytes, pos)?;
    require((1..=512).contains(&n))?;
    let next = order.long(bytes, pos + 2 + 12 * n)?;
    let mut fields = BTreeMap::new();
    for i in 0..n {
        let p = pos + 2 + 12 * i;
        let tag = order.word(bytes, p)?;
        let kind = order.word(bytes, p + 2)?;
        let count = order.long(bytes, p + 4)?;
        let unit = match kind {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => return Err(invalid()),
        };
        let size = count.checked_mul(unit).ok_or_else(invalid)?;
        *budget = budget.checked_sub(size).ok_or_else(invalid)?;
        let offset = if size <= 4 {
            p + 8
        } else {
            order
                .long(bytes, p + 8)?
                .checked_sub(base)
                .ok_or_else(invalid)?
        };
        let data = bytes.get(offset..offset + size).ok_or_else(invalid)?;
        require(
            fields
                .insert(
                    tag,
                    Field {
                        order,
                        kind,
                        count,
                        offset,
                        data,
                    },
                )
                .is_none(),
        )?;
    }
    Ok((Directory(fields), next))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Dng,
    Arw,
    Nef,
    Pef,
}
impl Format {
    fn hint(self) -> FormatHint {
        match self {
            Self::Dng => FormatHint::DNG,
            Self::Arw => FormatHint::ARW,
            Self::Nef => FormatHint::NEF,
            Self::Pef => FormatHint::PEF,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Dng => "DNG",
            Self::Arw => "ARW",
            Self::Nef => "NEF",
            Self::Pef => "PEF",
        }
    }
}

struct Layout {
    format: Format,
    raster: (usize, usize),
    orientation: usize,
    crop: Option<[usize; 4]>,
}

pub struct Sensor {
    pub width: usize,
    pub height: usize,
    pub orientation: usize,
    pub format: &'static str,
    raster: (usize, usize),
    crop: [usize; 4],
    src: RawSource,
    decoder: Box<dyn Decoder>,
}

fn check_raster(w: usize, h: usize) -> Result<()> {
    if !(16..=16384).contains(&w) || !(16..=16384).contains(&h) || w * h > 32_000_000 {
        return Err(EngineError::new(
            ErrorCode::Limit,
            "RAW raster must be 16–16384 px per axis, up to 32 MP",
        ));
    }
    Ok(())
}

fn preflight(bytes: &[u8]) -> Result<Layout> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(EngineError::new(
            ErrorCode::Limit,
            "RAW exceeds 96 MiB encoded size limit",
        ));
    }
    let order = Order::from_tiff(bytes)?;
    let root_pos = order.long(bytes, 4)?;
    let mut pending = vec![root_pos];
    let mut seen = BTreeSet::new();
    let mut budget = MAX_METADATA;
    let mut dirs = BTreeMap::new();
    let mut previews = Vec::new();
    while let Some(pos) = pending.pop() {
        require(pos >= 8 && seen.insert(pos) && seen.len() <= MAX_IFDS)?;
        let (dir, next) = directory(bytes, pos, 0, order, &mut budget)?;
        if next != 0 {
            pending.push(next);
        }
        for tag in [330, 34665, 34853, 40965] {
            if let Some(field) = dir.0.get(&tag) {
                require(field.kind == 4 && (1..=MAX_IFDS).contains(&field.count))?;
                for i in 0..field.count {
                    pending.push(field.number(i)?);
                }
            }
        }
        // rawler 0.8 also treats ICCProfile as an IFD pointer.
        require(!dir.has(34675) && pending.len() + seen.len() <= MAX_IFDS)?;
        if dir.has(513) || dir.has(514) {
            let (start, len) = (dir.one(513)?, dir.one(514)?);
            require(start >= 8 && len > 0 && start + len <= bytes.len())?;
            previews.push(start..start + len);
        }
        dirs.insert(pos, dir);
    }
    let root = &dirs[&root_pos];
    let format = if root.has(50706) {
        Format::Dng
    } else {
        let make = root.field(271)?;
        require(make.kind == 2 && make.count <= 64)?;
        let make = std::str::from_utf8(make.data).map_err(|_| invalid())?;
        match make.trim_end_matches('\0').trim_end() {
            "SONY" if matches!(order, Order::Little) => Format::Arw,
            "Nikon" | "NIKON CORPORATION" => Format::Nef,
            "PENTAX" | "PENTAX Corporation" | "RICOH IMAGING COMPANY, LTD." => Format::Pef,
            _ => return Err(invalid()),
        }
    };
    let dng = format == Format::Dng;
    if !dng {
        let model = root.field(272)?;
        require(model.kind == 2 && (1..=128).contains(&model.count))?;
    }
    let orientation = root.optional(274, 1)?;
    require((1..=8).contains(&orientation))?;
    // Disallow ambiguous decoder selection. Only IFD0 or a direct SubIFD
    // may describe the full CFA image. No auxiliary full-resolution pages.
    let mut candidates = dirs
        .iter()
        .filter(|(_, d)| d.has(262) && d.one(262).ok() == Some(32803));
    let (&pos, raw) = candidates.next().ok_or_else(invalid)?;
    require(candidates.next().is_none())?;
    if pos != root_pos {
        let subs = root.field(330)?;
        require((0..subs.count).any(|i| subs.number(i).ok() == Some(pos)))?;
    }
    for (&p, d) in &dirs {
        if p != pos {
            require(!d.has(324) && !d.has(325))?;
            require(
                (!d.has(259) || d.optional(254, 0)? & 1 == 1)
                    && (format != Format::Nef || !d.has(33422)),
            )?;
            if d.has(273) || d.has(279) {
                require(matches!(format, Format::Dng | Format::Nef))?;
                let (offsets, counts) = (d.field(273)?, d.field(279)?);
                require(
                    offsets.count == counts.count && previews.len() + offsets.count <= MAX_STRIPS,
                )?;
                for i in 0..offsets.count {
                    let (start, len) = (offsets.number(i)?, counts.number(i)?);
                    require(start >= 8 && len > 0 && start + len <= bytes.len())?;
                    previews.push(start..start + len);
                }
            }
        }
    }
    let (w, h) = (raw.one(256)?, raw.one(257)?);
    check_raster(w, h)?;
    require(w % 2 == 0 && h % 2 == 0)?;
    require(raw.optional(274, orientation)? == orientation)?;
    require(raw.optional(254, 0)? == 0 && raw.one(277)? == 1 && raw.values(33421)? == [2, 2])?;
    for tag in [266, 284, 317, 339, 50711, 50975, 52547] {
        require(raw.optional(tag, 1)? == 1)?;
    }
    let pattern = raw.field(33422)?;
    require(
        pattern.kind == 1
            && matches!(
                pattern.data,
                [0, 1, 1, 2] | [2, 1, 1, 0] | [1, 0, 2, 1] | [1, 2, 0, 1]
            ),
    )?;
    let bits = raw.one(258)?;
    let compression = raw.one(259)?;
    let lossless = dng && compression == 7;
    let row_bytes = if dng {
        let version = root.field(50706)?;
        require(version.kind == 1 && matches!(version.data, [1, 0..=7, _, _]))?;
        require(
            matches!(compression, 1 | 7)
                && matches!(bits, 12 | 14 | 16)
                && w * bits % 8 == 0
                && !raw.has(50712),
        )?;
        for directory in [root, raw] {
            if directory.has(50710) {
                let planes = directory.field(50710)?;
                require(planes.kind == 1 && planes.data == [0, 1, 2])?;
            }
            require(![50715, 50716, 50974].iter().any(|&tag| directory.has(tag)))?;
        }
        require(root.has(50721) || root.has(50722))?;
        for tag in [50721, 50722] {
            if let Some(f) = root.0.get(&tag) {
                require(f.kind == 10 && f.count == 9)?;
                for i in 0..9 {
                    require(order.long(f.data, i * 8 + 4)? != 0)?;
                }
            }
        }
        let repeat = if raw.has(50713) {
            raw.values(50713)?
        } else {
            [1, 1]
        };
        require(matches!(repeat, [1, 1] | [2, 2]))?;
        let white = raw.optional(50717, (1 << bits) - 1)?;
        require((1..(1 << bits)).contains(&white))?;
        if raw.has(50714) {
            let black = raw.field(50714)?;
            require(black.count == repeat[0] * repeat[1])?;
            for i in 0..black.count {
                if black.kind == 5 {
                    let denominator = order.long(black.data, 8 * i + 4)?;
                    require(
                        denominator > 0 && order.long(black.data, 8 * i)? < white * denominator,
                    )?;
                } else {
                    require(black.number(i)? < white)?;
                }
            }
        }
        w * bits / 8
    } else if format == Format::Arw {
        require(matches!(bits, 12 | 14 | 16))?;
        let bytes_per_site = match compression {
            1 => {
                require(raw.optional(0x7000, 0)? == 0)?;
                2
            }
            32767 => {
                require(
                    raw.optional(0x7000, 2)? == 2
                        && w % 32 == 0
                        && raw.field(0x7010)?.kind == 3
                        && raw.field(0x7010)?.count == 4,
                )?;
                // Rawler may try the older ARW1 layout with eight extra rows
                // if the profile's storage depth differs from the strip size.
                check_raster(w, h + 8)?;
                1
            }
            _ => return Err(invalid()),
        };
        if raw.has(0x7038) {
            let [width, height] = raw.values(0x7038)?;
            require((16..=w).contains(&width) && (16..=h).contains(&height))?;
        }
        check_sony(bytes, root, &dirs, &mut budget)?;
        w * bytes_per_site
    } else {
        let maker = dirs
            .get(&root.one(34665)?)
            .ok_or_else(invalid)?
            .field(37500)?;
        require(dirs.values().filter(|d| d.has(37500)).count() == 1)?;
        check_makernote(bytes, maker, format, &mut budget)?;
        match (format, compression, bits) {
            (Format::Nef, 1, 12 | 14 | 16) | (Format::Nef, 34713, 12 | 14) => {
                // The oldest Nikon path can substitute a 3040-site row.
                check_raster(w.max(3040), h)?;
                0
            }
            (Format::Pef, 1, 12 | 14 | 16) => 2 * w,
            (Format::Pef, 32773, 12) => w * 12 / 8,
            (Format::Pef, 65535, 12 | 14) => 0,
            _ => return Err(invalid()),
        }
    };
    let tiled = raw.has(324) || raw.has(325);
    let (offsets, sizes, unit_w, unit_h, chunks) = if tiled {
        require(dng && !raw.has(273) && !raw.has(279))?;
        let (tw, th) = (raw.one(322)?, raw.one(323)?);
        require((16..=16384).contains(&tw) && (16..=16384).contains(&th) && tw * bits % 8 == 0)?;
        let (cols, rows) = (w.div_ceil(tw), h.div_ceil(th));
        check_raster(cols * tw, rows * th)?;
        (raw.field(324)?, raw.field(325)?, tw, th, cols * rows)
    } else {
        let rows = raw.optional(278, h)?;
        require((1..=h).contains(&rows))?;
        (raw.field(273)?, raw.field(279)?, w, rows, h.div_ceil(rows))
    };
    require(
        matches!(offsets.kind, 3 | 4)
            && matches!(sizes.kind, 3 | 4)
            && (!dng || offsets.kind == 4 && sizes.kind == 4)
            && offsets.count == chunks
            && sizes.count == chunks
            && chunks <= MAX_STRIPS
            && (matches!(format, Format::Dng | Format::Nef) || chunks == 1)
            && (format != Format::Nef || chunks == 1 || sizes.kind == 4),
    )?;
    let mut end = 8;
    for i in 0..chunks {
        let (start, len) = (offsets.number(i)?, sizes.number(i)?);
        let rows = if tiled {
            unit_h
        } else {
            unit_h.min(h - i * unit_h)
        };
        require(start >= end && len > 0 && start + len <= bytes.len())?;
        if lossless {
            check_lossless_jpeg(&bytes[start..start + len], unit_w, rows)?;
        } else if row_bytes != 0 {
            let stride = if tiled { unit_w * bits / 8 } else { row_bytes };
            require(len == stride * rows)?;
        } else if format == Format::Nef {
            // NEF concatenates declared strips, and switches to YUV at a
            // distinct encoded size. Only allow the one-component CFA path.
            require((i == 0 || start == end) && len < w * h * 3)?;
            if compression == 1 {
                require(len >= w * bits / 8 * rows)?;
            }
        }
        end = start + len;
        require(previews.iter().all(|p| p.end <= start || p.start >= end))?;
        for (&addr, d) in &dirs {
            require(addr + 6 + 12 * d.0.len() <= start || addr >= end)?;
            require(
                d.0.values()
                    .all(|v| v.offset + v.data.len() <= start || v.offset >= end),
            )?;
        }
    }
    let [top, left, bottom, right] = if raw.has(50829) {
        raw.values(50829)?
    } else {
        [0, 0, h, w]
    };
    require(left + 16 <= right && top + 16 <= bottom && right <= w && bottom <= h)?;
    require(left % 2 == 0 && top % 2 == 0)?;
    let ([x, y], [width, height]) = if raw.has(50719) || raw.has(50720) {
        (raw.values(50719)?, raw.values(50720)?)
    } else {
        ([0, 0], [right - left, bottom - top])
    };
    require(width >= 2 && height >= 2 && left + x + width <= right && top + y + height <= bottom)?;
    // DNG crop tags are interpreted relative to ActiveArea. Sony uses
    // rawler's camera profile when the TIFF does not declare a crop.
    let crop = [left + x, top + y, left + x + width, top + y + height];
    if format == Format::Arw && raw.has(50720) {
        require(width % 2 == 0 && height % 2 == 0)?;
    }
    Ok(Layout {
        format,
        orientation,
        raster: (w, h),
        crop: dng.then_some(crop),
    })
}

fn check_lossless_jpeg(bytes: &[u8], width: usize, height: usize) -> Result<()> {
    // Rawler allocates the temporary JPEG raster from SOF3, independently
    // of the TIFF dimensions. Probe only a small prefix with the same parser.
    let prefix = &bytes[..bytes.len().min(4096)];
    let stream = std::panic::catch_unwind(|| LjpegDecompressor::new(prefix))
        .map_err(|_| invalid())?
        .map_err(|_| invalid())?;
    require(
        (stream.width(), stream.height()) == (width, height)
            && matches!(stream.components(), 1 | 2)
            && stream.super_h() == 1
            && stream.super_v() == 1,
    )
}

fn check_makernote(bytes: &[u8], maker: Field, format: Format, budget: &mut usize) -> Result<()> {
    require(maker.kind == 7 && maker.count >= 12)?;
    let (data, pos, order) = if format == Format::Nef {
        require(maker.data.starts_with(b"Nikon\0\x02"))?;
        let data = &maker.data[10..];
        let order = Order::from_tiff(data)?;
        require(order.long(data, 4)? == 8)?;
        (data, 8, order)
    } else if maker.data.starts_with(b"PENTAX") {
        let order = maker_order(&maker.data[8..])?;
        (maker.data, 10, order)
    } else {
        require(maker.data.starts_with(b"AOC\0"))?;
        let order = maker_order(&maker.data[4..])?;
        (bytes, maker.offset + 6, order)
    };
    directory(data, pos, 0, order, budget)?;
    Ok(())
}

fn maker_order(data: &[u8]) -> Result<Order> {
    match data.get(..2) {
        Some(b"II") => Ok(Order::Little),
        Some(b"MM") => Ok(Order::Big),
        _ => Err(invalid()),
    }
}

fn check_sony(
    bytes: &[u8],
    root: &Directory,
    dirs: &BTreeMap<usize, Directory>,
    budget: &mut usize,
) -> Result<()> {
    let exif = dirs.get(&root.one(34665)?).ok_or_else(invalid)?;
    let maker = exif.field(37500)?;
    require(
        dirs.values().filter(|d| d.has(37500)).count() == 1 && maker.kind == 7 && maker.count >= 12,
    )?;
    // Match rawler's Sony MakerNote directory location before it parses it.
    let off = if maker.data.starts_with(b"SONY DSC ") {
        12
    } else {
        0
    };
    let tag = maker.data.get(off..off + 2).ok_or_else(invalid)?;
    let (skip, order) = match tag {
        b"II" => (2, Order::Little),
        b"MM" => (2, Order::Big),
        _ => (0, Order::Little),
    };
    if off == 0 && skip == 0 {
        // Exclude other MakerNote headers recognized by rawler.
        require(
            ![
                b"OLYMP".as_slice(),
                b"EPSON",
                b"FUJIFILM",
                b"AOC\0",
                b"PENTAX",
                b"Nikon\0\x02",
            ]
            .iter()
            .any(|head| maker.data.starts_with(head)),
        )?;
    }
    directory(bytes, maker.offset + off + skip, 0, order, budget)?;
    let private = root.field(50740)?;
    require(private.kind == 1 && private.count == 4)?;
    let le = Order::Little;
    let (sr2, _) = directory(bytes, le.long(private.data, 0)?, 0, le, budget)?;
    let (start, len) = (sr2.one(0x7200)?, sr2.one(0x7201)?);
    let key = sr2.field(0x7221)?;
    require(
        key.kind == 7
            && key.count == 4
            && (8..=256 * 1024).contains(&len)
            && start + len <= bytes.len(),
    )?;
    let metadata = sony_metadata(&bytes[start..start + len], le.long(key.data, 0)? as u32);
    let (calibration, _) = directory(&metadata, 0, start, le, budget)?;
    let balance = if calibration.has(0x7303) {
        0x7303
    } else {
        0x7313
    };
    require(calibration.field(balance)?.count == 4)?;
    Ok(())
}

// SR2 calibration data contains one more TIFF directory. Read the standard
// Sony word stream as in rawler 0.8 arw.rs so its allocation counts are also
// checked before raw_image. rawler handles the actual calibration and pixels.
fn sony_metadata(data: &[u8], mut seed: u32) -> Vec<u8> {
    let mut pad = [0u32; 128];
    for value in &mut pad[..4] {
        seed = seed.wrapping_mul(48828125).wrapping_add(1);
        *value = seed;
    }
    pad[3] = (pad[3] << 1) | ((pad[0] ^ pad[2]) >> 31);
    for i in 4..127 {
        pad[i] = ((pad[i - 4] ^ pad[i - 2]) << 1) | ((pad[i - 3] ^ pad[i - 1]) >> 31);
    }
    let mut out = Vec::with_capacity(data.len());
    for (i, word) in data.chunks_exact(4).enumerate() {
        let mask = pad[i % 128] ^ pad[(i + 64) % 128];
        pad[(i + 127) % 128] = mask;
        out.extend_from_slice(&(u32::from_be_bytes(word.try_into().unwrap()) ^ mask).to_be_bytes());
    }
    out
}

pub fn inspect(bytes: Vec<u8>) -> Result<Sensor> {
    let layout = preflight(&bytes)?;
    std::panic::catch_unwind(|| {
        let src = RawSource::new_from_shared_vec(Arc::new(bytes));
        let tiff = GenericTiffReader::new(&mut src.reader(), 0, 0, Some(MAX_IFDS), &[])
            .map_err(|_| invalid())?;
        let loader = rawler::global_loader();
        // Select only the decoder whose allocation and offset rules were checked.
        let decoder: Box<dyn Decoder> = match layout.format {
            Format::Dng => Box::new(DngDecoder::new(&src, tiff, loader).map_err(|_| invalid())?),
            Format::Arw => Box::new(ArwDecoder::new(&src, tiff, loader).map_err(|_| invalid())?),
            Format::Nef => Box::new(NefDecoder::new(&src, tiff, loader).map_err(|_| invalid())?),
            Format::Pef => Box::new(PefDecoder::new(&src, tiff, loader).map_err(|_| invalid())?),
        };
        require(decoder.format_hint() == layout.format.hint())?;
        let crop = match layout.crop {
            Some(crop) => crop,
            None => {
                // These decoders expose their calibrated crop in dummy mode.
                // Rawler still reserves the bounded raster capacity in this mode.
                let raw = decoder
                    .raw_image(&src, &RawDecodeParams::default(), true)
                    .map_err(|_| invalid())?;
                checked_crop(&raw, layout.raster)?
            }
        };
        Ok(Sensor {
            width: crop[2] - crop[0],
            height: crop[3] - crop[1],
            orientation: layout.orientation,
            format: layout.format.label(),
            raster: layout.raster,
            crop,
            src,
            decoder,
        })
    })
    .unwrap_or_else(|_| Err(invalid()))
}

fn checked_crop(raw: &RawImage, raster: (usize, usize)) -> Result<[usize; 4]> {
    require((raw.width, raw.height) == raster && raw.cpp == 1)?;
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else {
        return Err(invalid());
    };
    let pattern: [usize; 4] = std::array::from_fn(|i| config.cfa.color_at(i / 2, i % 2));
    require(
        config.cfa.width == 2
            && config.cfa.height == 2
            && matches!(
                pattern,
                [0, 1, 1, 2] | [2, 1, 1, 0] | [1, 0, 2, 1] | [1, 2, 0, 1]
            ),
    )?;
    let full = [0, 0, raw.width, raw.height];
    let active = raw.active_area.map_or(full, |r| r.as_ltrb());
    let crop = raw.crop_area.map_or(active, |r| r.as_ltrb());
    for [left, top, right, bottom] in [active, crop] {
        require(
            left + 2 <= right && top + 2 <= bottom && right <= raw.width && bottom <= raw.height,
        )?;
    }
    require(
        crop[0] >= active[0]
            && crop[1] >= active[1]
            && crop[2] <= active[2]
            && crop[3] <= active[3],
    )?;
    Ok(crop)
}

impl Sensor {
    pub fn raster_long_edge(&self) -> usize {
        self.raster.0.max(self.raster.1)
    }

    pub fn decode(self, factor: usize) -> Result<Photo> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let raw = self
                .decoder
                .raw_image(&self.src, &RawDecodeParams::default(), false)
                .map_err(|_| invalid())?;
            let Sensor {
                decoder,
                src,
                raster,
                crop,
                orientation,
                width,
                height,
                ..
            } = self;
            drop(decoder);
            drop(src);
            require(checked_crop(&raw, raster)? == crop)?;
            let black = raw.blacklevel.as_bayer_array();
            let white = raw.whitelevel.as_bayer_array();
            require((0..4).all(|i| black[i] >= 0.0 && black[i] < white[i]))?;
            let turn = rawler::Orientation::from_u16(orientation as u16);
            let photo = develop_sensor(raw, turn, factor).map_err(|_| invalid())?;
            let (w, h) = (width.div_ceil(factor), height.div_ceil(factor));
            require((photo.w, photo.h) == if orientation >= 5 { (h, w) } else { (w, h) })?;
            Ok(photo)
        }))
        .unwrap_or_else(|_| Err(invalid()))
    }
}
