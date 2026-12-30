use std::collections::HashMap;
use std::hash::Hasher;
use std::io::Read;

use serde::Serialize;
use ttf_parser::{Face, OutlineBuilder, name_id};
use xxhash_rust::xxh64::Xxh64;

/// What the font viewer compares between two versions of a font file.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FontInfo {
    /// "TrueType", "OpenType (CFF)", with "WOFF" / "WOFF2" / "collection" when it applies.
    pub format: String,
    /// Faces in the file: more than one for a `.ttc` collection.
    pub faces: u32,
    pub family: Option<String>,
    pub style: Option<String>,
    pub version: Option<String>,
    pub weight: u16,
    pub italic: bool,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub x_height: Option<i16>,
    pub cap_height: Option<i16>,
    pub glyph_count: u16,
    /// Variation axes of a variable font.
    pub axes: Vec<FontAxis>,
    /// Every Unicode code point the font maps, ascending.
    pub codepoints: Vec<u32>,
    /// A hash of each code point's outline (same order), so redrawn glyphs can be found; 0 for none.
    pub outlines: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FontAxis {
    pub tag: String,
    pub name: Option<String>,
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

/// Reads a TTF / OTF / TTC / WOFF / WOFF2 file.
///
/// # Errors
/// A plain-words reason when the bytes aren't a font gitgud can read.
pub fn read_font(bytes: &[u8], face: u32) -> Result<FontInfo, String> {
    let (sfnt, wrapper) = unwrap_web_font(bytes)?;
    let faces = ttf_parser::fonts_in_collection(&sfnt).unwrap_or(1);
    let f =
        Face::parse(&sfnt, face).map_err(|e| format!("not a font this viewer can read ({e})"))?;
    let name = |id: u16| {
        f.names()
            .into_iter()
            .filter(|n| n.name_id == id && n.is_unicode())
            .find_map(|n| n.to_string())
    };
    let mut format = if f.tables().cff.is_some() || f.tables().cff2.is_some() {
        "OpenType (CFF)".to_owned()
    } else {
        "TrueType".to_owned()
    };
    if let Some(w) = wrapper {
        format = format!("{w} · {format}");
    }
    if faces > 1 {
        format.push_str(" · collection");
    }
    // 139 KB bitset covers all Unicode scalar values (0..=0x10_FFFF) so duplicate
    // cmap subtables cannot blow up memory.
    let mut seen = vec![0u64; 17_408];
    if let Some(cmap) = f.tables().cmap {
        for sub in cmap.subtables {
            if sub.is_unicode() {
                sub.codepoints(|c| {
                    if c <= 0x10_FFFF {
                        seen[(c >> 6) as usize] |= 1u64 << (c & 63);
                    }
                });
            }
        }
    }
    let count: usize = seen.iter().map(|w| w.count_ones() as usize).sum();
    let mut codepoints = Vec::with_capacity(count);
    let mut outlines = Vec::with_capacity(count);
    // Many code points can share a glyph (a cmap group may map whole planes to one).
    let mut hashes: HashMap<u16, u32> = HashMap::new();
    for (word_ix, mut word) in seen.into_iter().enumerate() {
        while word != 0 {
            let bit = word.trailing_zeros() as usize;
            word &= word - 1;
            let c = ((word_ix << 6) | bit) as u32;
            let Some(gid) = char::from_u32(c).and_then(|ch| f.glyph_index(ch)) else {
                continue;
            };
            let hashed = *hashes.entry(gid.0).or_insert_with(|| {
                let mut hash = OutlineHash(Xxh64::new(0));
                f.outline_glyph(gid, &mut hash)
                    .map_or(0, |_| (hash.0.finish() as u32).max(1))
            });
            codepoints.push(c);
            outlines.push(hashed);
        }
    }
    let axes = f
        .variation_axes()
        .into_iter()
        .map(|a| FontAxis {
            tag: a.tag.to_string(),
            name: name(a.name_id),
            min: a.min_value,
            default: a.def_value,
            max: a.max_value,
        })
        .collect();
    Ok(FontInfo {
        format,
        faces,
        family: name(name_id::TYPOGRAPHIC_FAMILY).or_else(|| name(name_id::FAMILY)),
        style: name(name_id::TYPOGRAPHIC_SUBFAMILY).or_else(|| name(name_id::SUBFAMILY)),
        version: name(name_id::VERSION),
        weight: f.weight().to_number(),
        italic: f.is_italic(),
        units_per_em: f.units_per_em(),
        ascender: f.ascender(),
        descender: f.descender(),
        line_gap: f.line_gap(),
        x_height: f.x_height(),
        cap_height: f.capital_height(),
        glyph_count: f.number_of_glyphs(),
        axes,
        codepoints,
        outlines,
    })
}

/// The plain sfnt inside a WOFF or WOFF2 file, and which wrapper it came in.
fn unwrap_web_font(
    bytes: &[u8],
) -> Result<(std::borrow::Cow<'_, [u8]>, Option<&'static str>), String> {
    if bytes.starts_with(b"wOF2") {
        validate_woff2(bytes)?;
        let decoded = std::panic::catch_unwind(|| {
            woff2_patched::decode::convert_woff2_to_ttf(&mut &bytes[..])
        })
        .map_err(|_| "this WOFF2 file is damaged".to_owned())?;
        let sfnt = decoded.map_err(|e| format!("this WOFF2 file can't be decoded ({e})"))?;
        return Ok((std::borrow::Cow::Owned(sfnt), Some("WOFF2")));
    }
    if bytes.starts_with(b"wOFF") {
        return woff1_to_sfnt(bytes).map(|s| (std::borrow::Cow::Owned(s), Some("WOFF")));
    }
    Ok((std::borrow::Cow::Borrowed(bytes), None))
}

fn woff2_too_large() -> String {
    format!(
        "this WOFF2 file unpacks to over {} MiB",
        MAX_SFNT_BYTES >> 20
    )
}

fn read_u8_at(bytes: &[u8], cursor: &mut usize) -> Result<u8, String> {
    let b = *bytes
        .get(*cursor)
        .ok_or_else(|| "this WOFF2 file is damaged".to_owned())?;
    *cursor += 1;
    Ok(b)
}

fn read_slice_at<'a>(bytes: &'a [u8], cursor: &mut usize, len: usize) -> Result<&'a [u8], String> {
    let end = cursor
        .checked_add(len)
        .ok_or_else(|| "this WOFF2 file is damaged".to_owned())?;
    let slice = bytes
        .get(*cursor..end)
        .ok_or_else(|| "this WOFF2 file is damaged".to_owned())?;
    *cursor = end;
    Ok(slice)
}

fn read_woff2_base128(bytes: &[u8], cursor: &mut usize) -> Result<u32, String> {
    let bad = || "this WOFF2 file is damaged".to_owned();
    let mut accum = 0u32;
    for i in 0..5 {
        let byte = read_u8_at(bytes, cursor)?;
        if i == 0 && byte == 0x80 {
            return Err(bad());
        }
        if accum >> 25 != 0 {
            return Err(bad());
        }
        accum = (accum << 7) | u32::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return Ok(accum);
        }
    }
    Err(bad())
}

fn read_woff2_255_u16(bytes: &[u8], cursor: &mut usize) -> Result<u16, String> {
    const ONE_MORE_BYTE_CODE_1: u8 = 255;
    const ONE_MORE_BYTE_CODE_2: u8 = 254;
    const WORD_CODE: u8 = 253;
    const LOWEST_UCODE: u16 = 253;
    let code = read_u8_at(bytes, cursor)?;
    match code {
        WORD_CODE => {
            let b = read_slice_at(bytes, cursor, 2)?;
            Ok(u16::from_be_bytes([b[0], b[1]]))
        }
        ONE_MORE_BYTE_CODE_1 => Ok(u16::from(read_u8_at(bytes, cursor)?) + LOWEST_UCODE),
        ONE_MORE_BYTE_CODE_2 => Ok(u16::from(read_u8_at(bytes, cursor)?) + 2 * LOWEST_UCODE),
        _ => Ok(u16::from(code)),
    }
}

fn check_brotli_cap(stream: &[u8], limit: usize) -> Result<(), String> {
    let mut dec = brotli_decompressor::Decompressor::new(stream, 4096);
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    loop {
        let n = dec
            .read(&mut buf)
            .map_err(|_| "this WOFF2 file is damaged".to_owned())?;
        if n == 0 {
            return Ok(());
        }
        total = total.checked_add(n).ok_or_else(woff2_too_large)?;
        if total > limit {
            return Err(woff2_too_large());
        }
    }
}

fn validate_woff2(bytes: &[u8]) -> Result<(), String> {
    use crate::bin_io::{be16, be32};
    let bad = || "this WOFF2 file is damaged".to_owned();
    if bytes.len() < 48 {
        return Err(bad());
    }
    let flavor = be32(bytes, 4).ok_or_else(bad)?;
    let num_tables = usize::from(be16(bytes, 12).ok_or_else(bad)?);
    if num_tables == 0 || num_tables > MAX_TABLES {
        return Err(bad());
    }
    let total_sfnt = be32(bytes, 16).ok_or_else(bad)? as usize;
    if total_sfnt > MAX_SFNT_BYTES {
        return Err(woff2_too_large());
    }
    let mut cursor = 48usize;
    let mut total_orig = 0usize;
    let mut total_src = 0usize;
    for _ in 0..num_tables {
        let flags = read_u8_at(bytes, &mut cursor)?;
        let table_ref = flags & 0x3f;
        let is_glyf_or_loca = if table_ref == 0x3f {
            let tag = read_slice_at(bytes, &mut cursor, 4)?;
            tag == b"glyf" || tag == b"loca"
        } else {
            table_ref == 10 || table_ref == 11
        };
        let orig_len = read_woff2_base128(bytes, &mut cursor)? as usize;
        let xform_ver = flags & 0xC0;
        let is_null = if is_glyf_or_loca {
            xform_ver == 0xC0
        } else {
            xform_ver == 0x00
        };
        let src_len = if is_null {
            orig_len
        } else {
            read_woff2_base128(bytes, &mut cursor)? as usize
        };
        total_orig = total_orig
            .checked_add(orig_len)
            .ok_or_else(woff2_too_large)?;
        total_src = total_src.checked_add(src_len).ok_or_else(woff2_too_large)?;
        if total_orig > MAX_SFNT_BYTES || total_src > MAX_SFNT_BYTES {
            return Err(woff2_too_large());
        }
    }
    if flavor == u32::from_be_bytes(*b"ttcf") {
        let _version = read_slice_at(bytes, &mut cursor, 4)?;
        let num_fonts = usize::from(read_woff2_255_u16(bytes, &mut cursor)?);
        if num_fonts == 0 || num_fonts > MAX_TABLES {
            return Err(bad());
        }
        for _ in 0..num_fonts {
            let font_tables = usize::from(read_woff2_255_u16(bytes, &mut cursor)?);
            if font_tables == 0 || font_tables > MAX_TABLES {
                return Err(bad());
            }
            let _font_flavor = read_slice_at(bytes, &mut cursor, 4)?;
            for _ in 0..font_tables {
                let idx = usize::from(read_woff2_255_u16(bytes, &mut cursor)?);
                if idx >= num_tables {
                    return Err(bad());
                }
            }
        }
    }
    check_brotli_cap(&bytes[cursor..], MAX_SFNT_BYTES)
}

/// More tables than any font has: past it the header is damaged.
const MAX_TABLES: usize = 1024;
/// The most a WOFF file may unpack to, so a tiny file can't claim gigabytes.
const MAX_SFNT_BYTES: usize = 64 << 20;

/// Rebuilds the sfnt a WOFF 1.0 file wraps: each table is stored zlib-compressed
/// unless compressing didn't shrink it.
fn woff1_to_sfnt(b: &[u8]) -> Result<Vec<u8>, String> {
    use crate::bin_io::{be16, be32};
    let bad = || "this WOFF file is damaged".to_owned();
    let flavor = be32(b, 4).ok_or_else(bad)?;
    let num = usize::from(be16(b, 12).ok_or_else(bad)?);
    if num == 0 || num > MAX_TABLES {
        return Err(bad());
    }
    let mut tables = Vec::with_capacity(num);
    let mut total_orig = 0usize;
    let mut total_comp = 0usize;
    for i in 0..num {
        let e = 44 + i * 20;
        let tag = be32(b, e).ok_or_else(bad)?;
        let offset = be32(b, e + 4).ok_or_else(bad)? as usize;
        let comp = be32(b, e + 8).ok_or_else(bad)? as usize;
        let orig = be32(b, e + 12).ok_or_else(bad)? as usize;
        let checksum = be32(b, e + 16).ok_or_else(bad)?;
        if comp > orig {
            return Err(bad());
        }
        total_orig = total_orig.checked_add(orig).ok_or_else(bad)?;
        total_comp = total_comp.checked_add(comp).ok_or_else(bad)?;
        if total_orig > MAX_SFNT_BYTES || total_comp > MAX_SFNT_BYTES {
            return Err(format!(
                "this WOFF file unpacks to over {} MiB",
                MAX_SFNT_BYTES >> 20
            ));
        }
        let raw = b
            .get(offset..offset.checked_add(comp).ok_or_else(bad)?)
            .ok_or_else(bad)?;
        let data = if comp < orig {
            let mut out = Vec::with_capacity(orig.min(64 * 1024));
            flate2::read::ZlibDecoder::new(raw)
                .take(orig as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| bad())?;
            if out.len() != orig {
                return Err(bad());
            }
            out
        } else {
            raw.to_vec()
        };
        tables.push((tag, checksum, data));
    }
    tables.sort_by_key(|t| t.0);
    let mut out = Vec::new();
    out.extend_from_slice(&flavor.to_be_bytes());
    let n = u16::try_from(num).map_err(|_| bad())?;
    let pow = 1u16 << (15 - n.leading_zeros());
    let dir_size = num
        .checked_mul(16)
        .and_then(|d| 12usize.checked_add(d))
        .ok_or_else(bad)?;
    let search_range = pow.checked_mul(16).ok_or_else(bad)?;
    let range_shift = n
        .checked_mul(16)
        .and_then(|t| t.checked_sub(search_range))
        .ok_or_else(bad)?;
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&(pow.trailing_zeros() as u16).to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    let mut offset = dir_size;
    let mut body = Vec::new();
    for (tag, checksum, data) in &tables {
        let offset_u32 = u32::try_from(offset).map_err(|_| bad())?;
        let data_len_u32 = u32::try_from(data.len()).map_err(|_| bad())?;
        out.extend_from_slice(&tag.to_be_bytes());
        out.extend_from_slice(&checksum.to_be_bytes());
        out.extend_from_slice(&offset_u32.to_be_bytes());
        out.extend_from_slice(&data_len_u32.to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = dir_size.checked_add(body.len()).ok_or_else(bad)?;
    }
    out.extend_from_slice(&body);
    Ok(out)
}

/// Feeds a glyph's outline commands into a hash.
struct OutlineHash(Xxh64);

impl OutlineHash {
    fn put(&mut self, op: u8, pts: &[f32]) {
        self.0.write_u8(op);
        for p in pts {
            self.0.write_u32(p.to_bits());
        }
    }
}

impl OutlineBuilder for OutlineHash {
    fn move_to(&mut self, x: f32, y: f32) {
        self.put(b'M', &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.put(b'L', &[x, y]);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.put(b'Q', &[x1, y1, x, y]);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.put(b'C', &[x1, y1, x2, y2, x, y]);
    }
    fn close(&mut self) {
        self.put(b'Z', &[]);
    }
}

/// A minimal TrueType font for tests: glyphs .notdef, "A" (a square) and "B" drawn
/// through `b_points`.
#[cfg(any(test, feature = "test-util"))]
pub mod fixture {
    #[must_use]
    pub fn tiny_ttf(b_points: &[(i16, i16)]) -> Vec<u8> {
        fn table(tag: &[u8; 4], data: Vec<u8>) -> ([u8; 4], Vec<u8>) {
            (*tag, data)
        }
        let glyph = |pts: &[(i16, i16)]| {
            let mut g = Vec::new();
            g.extend_from_slice(&1i16.to_be_bytes());
            for v in [0i16, 0, 500, 500] {
                g.extend_from_slice(&v.to_be_bytes());
            }
            g.extend_from_slice(&((pts.len() - 1) as u16).to_be_bytes());
            g.extend_from_slice(&0u16.to_be_bytes());
            g.extend(std::iter::repeat_n(1u8, pts.len()));
            let (mut px, mut py) = (0i16, 0i16);
            let mut xs = Vec::new();
            let mut ys = Vec::new();
            for &(x, y) in pts {
                xs.extend_from_slice(&(x - px).to_be_bytes());
                ys.extend_from_slice(&(y - py).to_be_bytes());
                (px, py) = (x, y);
            }
            g.extend(xs);
            g.extend(ys);
            while g.len() % 4 != 0 {
                g.push(0);
            }
            g
        };
        let a = glyph(&[(0, 0), (0, 500), (500, 500), (500, 0)]);
        let b = glyph(b_points);
        let mut glyf = a.clone();
        glyf.extend(&b);
        let loca: Vec<u8> = [0u32, 0, a.len() as u32, (a.len() + b.len()) as u32]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[50..52].copy_from_slice(&1i16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&3u16.to_be_bytes());
        let mut maxp = vec![0u8; 6];
        maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&3u16.to_be_bytes());
        let hmtx: Vec<u8> = (0..3).flat_map(|_| [0x02, 0x58, 0, 0]).collect();
        // cmap format 4: 'A' -> 1, 'B' -> 2.
        let mut sub = Vec::new();
        for v in [4u16, 32, 0, 4, 4, 1, 0, 0x42, 0xFFFF, 0, 0x41, 0xFFFF] {
            sub.extend_from_slice(&v.to_be_bytes());
        }
        sub.extend_from_slice(&(-0x40i16).to_be_bytes());
        sub.extend_from_slice(&1i16.to_be_bytes());
        sub.extend_from_slice(&[0, 0, 0, 0]);
        let mut cmap = Vec::new();
        for v in [0u16, 1, 3, 1] {
            cmap.extend_from_slice(&v.to_be_bytes());
        }
        cmap.extend_from_slice(&12u32.to_be_bytes());
        cmap.extend(sub);
        let mut tables = vec![
            table(b"cmap", cmap),
            table(b"glyf", glyf),
            table(b"head", head),
            table(b"hhea", hhea),
            table(b"hmtx", hmtx),
            table(b"loca", loca),
            table(b"maxp", maxp),
        ];
        tables.sort_by_key(|t| t.0);
        let n = tables.len();
        let mut out = Vec::new();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        for v in [n as u16, 64, 2, (n * 16 - 64) as u16] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        let mut offset = 12 + n * 16;
        let mut body = Vec::new();
        for (tag, data) in &tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            body.extend(data);
            while body.len() % 4 != 0 {
                body.push(0);
            }
            offset = 12 + n * 16 + body.len();
        }
        out.extend(body);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::tiny_ttf;
    use super::*;
    use crate::bin_io::{be16, be32};

    /// Wraps an sfnt in WOFF 1.0, compressing each table.
    fn to_woff1(sfnt: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let num = usize::from(be16(sfnt, 4).unwrap());
        let mut dir = Vec::new();
        let mut body = Vec::new();
        let base = 44 + num * 20;
        for i in 0..num {
            let e = 12 + i * 16;
            let tag = be32(sfnt, e).unwrap();
            let off = be32(sfnt, e + 8).unwrap() as usize;
            let len = be32(sfnt, e + 12).unwrap() as usize;
            let data = &sfnt[off..off + len];
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
            z.write_all(data).unwrap();
            let comp = z.finish().unwrap();
            let stored = if comp.len() < data.len() {
                comp
            } else {
                data.to_vec()
            };
            for v in [
                tag,
                (base + body.len()) as u32,
                stored.len() as u32,
                len as u32,
                0,
            ] {
                dir.extend_from_slice(&v.to_be_bytes());
            }
            body.extend(stored);
            while body.len() % 4 != 0 {
                body.push(0);
            }
        }
        let mut out = b"wOFF".to_vec();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&((base + body.len()) as u32).to_be_bytes());
        out.extend_from_slice(&(num as u16).to_be_bytes());
        out.extend_from_slice(&[0; 2]);
        out.extend_from_slice(&(sfnt.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0; 24]);
        out.extend(dir);
        out.extend(body);
        out
    }

    #[test]
    fn reads_code_points_and_spots_a_redrawn_glyph() {
        let before = read_font(&tiny_ttf(&[(0, 0), (250, 500), (500, 0)]), 0).unwrap();
        let after = read_font(&tiny_ttf(&[(0, 0), (250, 600), (500, 0)]), 0).unwrap();
        assert_eq!(before.codepoints, vec![0x41, 0x42]);
        assert_eq!(before.format, "TrueType");
        assert_eq!((before.units_per_em, before.glyph_count), (1000, 3));
        assert_eq!(
            before.outlines[0], after.outlines[0],
            "A is the same square"
        );
        assert_ne!(before.outlines[1], after.outlines[1], "B's apex moved");
        assert!(before.outlines.iter().all(|&h| h != 0));
    }

    #[test]
    fn unwraps_woff_and_refuses_what_isnt_a_font() {
        let sfnt = tiny_ttf(&[(0, 0), (250, 500), (500, 0)]);
        let woff = read_font(&to_woff1(&sfnt), 0).unwrap();
        assert_eq!(woff.format, "WOFF · TrueType");
        assert_eq!(woff.outlines, read_font(&sfnt, 0).unwrap().outlines);
        assert!(read_font(b"not a font at all", 0).is_err());
        assert!(read_font(b"wOF2 broken", 0).is_err());
    }

    #[test]
    fn refuses_a_woff2_that_claims_gigabytes() {
        let mut woff2 = b"wOF2\0\x01\0\0".to_vec();
        woff2.resize(48, 0);
        woff2[12..14].copy_from_slice(&1u16.to_be_bytes());
        woff2[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        let err = read_font(&woff2, 0).unwrap_err();
        assert!(err.contains("unpacks to over"), "{err}");
    }

    fn encode_woff2_base128(mut v: u32, out: &mut Vec<u8>) {
        let mut buf = [0u8; 5];
        let mut n = 0;
        loop {
            buf[n] = (v & 0x7F) as u8;
            v >>= 7;
            n += 1;
            if v == 0 {
                break;
            }
        }
        for i in (0..n).rev() {
            let b = buf[i] | if i > 0 { 0x80 } else { 0 };
            out.push(b);
        }
    }

    #[test]
    fn refuses_a_woff2_with_huge_table_directory_despite_small_header() {
        let mut woff2 = b"wOF2\0\x01\0\0".to_vec();
        woff2.resize(48, 0);
        woff2[12..14].copy_from_slice(&1u16.to_be_bytes());
        woff2[16..20].copy_from_slice(&1024u32.to_be_bytes());
        // Known table 'cmap' (0), null transform (0x00), orig_length = u32::MAX.
        woff2.push(0);
        encode_woff2_base128(u32::MAX, &mut woff2);
        let err = read_font(&woff2, 0).unwrap_err();
        assert!(err.contains("over 64 MiB"), "{err}");

        // Two tables whose sum exceeds MAX_SFNT_BYTES even though each alone fits.
        let mut two = b"wOF2\0\x01\0\0".to_vec();
        two.resize(48, 0);
        two[12..14].copy_from_slice(&2u16.to_be_bytes());
        two[16..20].copy_from_slice(&1024u32.to_be_bytes());
        two.push(0);
        encode_woff2_base128(40 << 20, &mut two);
        two.push(1);
        encode_woff2_base128(40 << 20, &mut two);
        let err = read_font(&two, 0).unwrap_err();
        assert!(err.contains("over 64 MiB"), "{err}");

        // Zero and over-MAX_TABLES counts are rejected.
        let mut zero = b"wOF2\0\x01\0\0".to_vec();
        zero.resize(48, 0);
        assert!(read_font(&zero, 0).is_err());
        let mut many = zero;
        many[12..14].copy_from_slice(&((MAX_TABLES as u16) + 1).to_be_bytes());
        assert!(read_font(&many, 0).is_err());
    }

    #[test]
    fn rejects_brotli_stream_past_cap() {
        // Valid uncompressed Brotli block encoding 64 bytes of 'A' (RFC 7932 LSB-first).
        let payload = [0xf0u8, 0x03, 0x10];
        let mut stream = payload.to_vec();
        stream.extend(std::iter::repeat_n(b'A', 64));
        stream.push(0x03); // ISLAST + ISLASTEMPTY
        assert!(check_brotli_cap(&stream, 64).is_ok());
        let err = check_brotli_cap(&stream, 32).unwrap_err();
        assert!(err.contains("over 64 MiB"), "{err}");
    }

    #[test]
    fn refuses_a_woff_that_claims_gigabytes() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&vec![0u8; 1 << 20]).unwrap();
        let packed = z.finish().unwrap();
        let mut woff = b"wOFF\0\x01\0\0".to_vec();
        woff.resize(12, 0);
        woff.extend_from_slice(&1u16.to_be_bytes());
        woff.resize(44, 0);
        for v in [
            u32::from_be_bytes(*b"glyf"),
            64,
            packed.len() as u32,
            u32::MAX,
            0,
        ] {
            woff.extend_from_slice(&v.to_be_bytes());
        }
        woff.extend_from_slice(&packed);
        let err = read_font(&woff, 0).unwrap_err();
        assert!(err.contains("over 64 MiB"), "{err}");
        // The same table, claiming less than it unpacks to.
        woff[56..60].copy_from_slice(&1000u32.to_be_bytes());
        assert!(read_font(&woff, 0).is_err());
    }

    #[test]
    fn refuses_zero_table_woff_and_truncated_orig_claim() {
        let mut zero = b"wOFF\0\x01\0\0".to_vec();
        zero.resize(44, 0);
        assert!(read_font(&zero, 0).is_err());

        let mut bomb = b"wOFF\0\x01\0\0".to_vec();
        bomb.resize(12, 0);
        bomb.extend_from_slice(&1u16.to_be_bytes());
        bomb.resize(44, 0);
        for v in [u32::from_be_bytes(*b"glyf"), 64, 2, 64 << 20, 0] {
            bomb.extend_from_slice(&v.to_be_bytes());
        }
        bomb.extend_from_slice(&[0x78, 0x9c]);
        assert!(read_font(&bomb, 0).is_err());
    }
}
