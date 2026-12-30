use std::io::Cursor;

use image::{ImageFormat, ImageReader, RgbaImage};
use image_dds::{ImageFormat as DdsImageFormat, Surface, ddsfile::Dds};
use rayon::prelude::*;

/// 8192 × 8192, Unity's usual largest texture.
const MAX_PIXELS: usize = 8192 * 8192;

/// How many pixels an image has, when there are some and not too many to decode.
fn pixel_count(width: u32, height: u32) -> Result<usize, String> {
    (width as usize)
        .checked_mul(height as usize)
        .filter(|n| (1..=MAX_PIXELS).contains(n))
        .ok_or_else(|| "invalid dimensions".to_owned())
}

/// The size in an image's header, refused as in [`pixel_count`].
pub(super) fn checked_dimensions(reader: ImageReader<Cursor<&[u8]>>) -> Result<(u32, u32), String> {
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    pixel_count(w, h)?;
    Ok((w, h))
}

pub(super) fn decode_tga_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    if data.len() < 18 {
        return Err("truncated header".into());
    }
    let id_len = data[0] as usize;
    let color_map_type = data[1];
    let image_type = data[2];
    if color_map_type != 0 {
        return Err("color-mapped TGA is unsupported".into());
    }
    let width = u16::from_le_bytes([data[12], data[13]]) as u32;
    let height = u16::from_le_bytes([data[14], data[15]]) as u32;
    let bpp = data[16];
    let descriptor = data[17];
    let pixel_count = pixel_count(width, height)?;
    let bytes_per_pixel = match bpp {
        8 => 1usize,
        24 => 3,
        32 => 4,
        _ => return Err(format!("unsupported bit depth {bpp}")),
    };
    // RLE packs at most 128 pixels per packet: a short file can't hold a big image,
    // so it is refused before the pixel buffer is allocated.
    if pixel_count > data.len().saturating_mul(128) {
        return Err("truncated: too little data for its dimensions".into());
    }
    let mut offset = 18 + id_len;
    if offset > data.len() {
        return Err("truncated pixel offset".into());
    }

    let rle = matches!(image_type, 10 | 11);
    let gray = matches!(image_type, 3 | 11);
    if !matches!(image_type, 2 | 3 | 10 | 11)
        || (gray && bytes_per_pixel != 1)
        || (!gray && bytes_per_pixel == 1)
    {
        return Err(format!("unsupported TGA image type {image_type}"));
    }

    let total_raw = pixel_count * bytes_per_pixel;
    if !rle {
        if offset + total_raw > data.len() {
            return Err("truncated uncompressed pixel data".into());
        }
    } else if pixel_count > data.len().saturating_sub(offset).saturating_mul(128) {
        return Err("truncated RLE pixel data".into());
    }
    let mut raw = Vec::with_capacity(total_raw);
    if !rle {
        raw.extend_from_slice(&data[offset..offset + total_raw]);
    } else {
        while raw.len() < pixel_count * bytes_per_pixel {
            if offset >= data.len() {
                return Err("truncated RLE packet".into());
            }
            let packet = data[offset];
            offset += 1;
            let count = ((packet & 0x7f) as usize) + 1;
            if packet & 0x80 != 0 {
                if offset + bytes_per_pixel > data.len() {
                    return Err("truncated RLE run pixel".into());
                }
                let px = &data[offset..offset + bytes_per_pixel];
                offset += bytes_per_pixel;
                for _ in 0..count {
                    if raw.len() >= pixel_count * bytes_per_pixel {
                        break;
                    }
                    raw.extend_from_slice(px);
                }
            } else {
                let need = count * bytes_per_pixel;
                if offset + need > data.len() {
                    return Err("truncated RLE raw packet".into());
                }
                let take = need.min(pixel_count * bytes_per_pixel - raw.len());
                raw.extend_from_slice(&data[offset..offset + take]);
                offset += need;
            }
        }
    }

    let top_down = descriptor & 0x20 != 0;
    let right_to_left = descriptor & 0x10 != 0;
    let mut rgba = vec![0u8; pixel_count * 4];
    for y in 0..height as usize {
        let dst_y = if top_down { y } else { height as usize - 1 - y };
        for x in 0..width as usize {
            let dst_x = if right_to_left {
                width as usize - 1 - x
            } else {
                x
            };
            let src_i = (y * width as usize + x) * bytes_per_pixel;
            let dst_i = (dst_y * width as usize + dst_x) * 4;
            match bytes_per_pixel {
                1 => {
                    let g = raw[src_i];
                    rgba[dst_i..dst_i + 4].copy_from_slice(&[g, g, g, 255]);
                }
                3 => {
                    rgba[dst_i..dst_i + 4].copy_from_slice(&[
                        raw[src_i + 2],
                        raw[src_i + 1],
                        raw[src_i],
                        255,
                    ]);
                }
                4 => {
                    rgba[dst_i..dst_i + 4].copy_from_slice(&[
                        raw[src_i + 2],
                        raw[src_i + 1],
                        raw[src_i],
                        raw[src_i + 3],
                    ]);
                }
                _ => {}
            }
        }
    }

    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "TGA image size overflow".to_owned())
}

pub(super) fn decode_psd_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    if data.len() < 26 || &data[0..4] != b"8BPS" {
        return Err("missing 8BPS header".into());
    }
    let version = u16::from_be_bytes([data[4], data[5]]);
    if version != 1 {
        return Err(format!("unsupported PSD version {version}"));
    }
    let channels = u16::from_be_bytes([data[12], data[13]]) as usize;
    let height = u32::from_be_bytes([data[14], data[15], data[16], data[17]]);
    let width = u32::from_be_bytes([data[18], data[19], data[20], data[21]]);
    let depth = u16::from_be_bytes([data[22], data[23]]);
    let color_mode = u16::from_be_bytes([data[24], data[25]]);
    if !matches!(depth, 8 | 16) || !matches!(color_mode, 1 | 3) || channels == 0 {
        return Err("only 8/16-bit Grayscale/RGB flat PSDs are supported".into());
    }
    let pixels = pixel_count(width, height)?;

    let mut pos = 26usize;
    for _ in 0..3 {
        if pos + 4 > data.len() {
            return Err("truncated section length".into());
        }
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        pos = pos
            .checked_add(4 + len)
            .filter(|&p| p <= data.len())
            .ok_or_else(|| "truncated section body".to_owned())?;
    }

    if pos + 2 > data.len() {
        return Err("missing compression method".into());
    }
    let compression = u16::from_be_bytes([data[pos], data[pos + 1]]);
    pos += 2;
    // PackBits expands at most 128 times: refuse a short file before allocating planes.
    if pixels > (data.len() - pos).saturating_mul(128) {
        return Err("truncated: too little data for its dimensions".into());
    }
    let sample_bytes = usize::from(depth / 8);
    let row_bytes = (width as usize) * sample_bytes;
    let plane_bytes = pixels * sample_bytes;
    let used_channels = channels.min(4);
    let line_lens = match compression {
        0 => {
            let need = plane_bytes
                .checked_mul(channels)
                .ok_or_else(|| "PSD channel size overflow".to_owned())?;
            if pos + need > data.len() {
                return Err("truncated raw PSD data".into());
            }
            Vec::new()
        }
        1 => {
            let row_count = channels * (height as usize);
            if pos + row_count * 2 > data.len() {
                return Err("truncated PackBits line table".into());
            }
            let mut lens = Vec::with_capacity(row_count);
            for i in 0..row_count {
                let b = pos + i * 2;
                lens.push(u16::from_be_bytes([data[b], data[b + 1]]) as usize);
            }
            pos += row_count * 2;
            lens
        }
        _ => return Err(format!("unsupported PSD compression {compression}")),
    };
    let mut planes = vec![vec![255u8; pixels]; used_channels];

    match compression {
        0 => {
            for (c, plane) in planes.iter_mut().enumerate().take(used_channels) {
                let start = pos + c * plane_bytes;
                if sample_bytes == 1 {
                    plane.copy_from_slice(&data[start..start + pixels]);
                } else {
                    for (i, dst) in plane.iter_mut().enumerate() {
                        *dst = data[start + i * 2];
                    }
                }
            }
        }
        1 => {
            let mut row_buf = if sample_bytes == 2 {
                vec![0u8; row_bytes]
            } else {
                Vec::new()
            };
            for c in 0..channels {
                for y in 0..height as usize {
                    let len = line_lens[c * height as usize + y];
                    if pos + len > data.len() {
                        return Err("truncated PackBits scanline".into());
                    }
                    let scan = &data[pos..pos + len];
                    pos += len;
                    if c < used_channels {
                        let dst = &mut planes[c][y * width as usize..(y + 1) * width as usize];
                        if sample_bytes == 1 {
                            unpack_bits(scan, dst)?;
                        } else {
                            row_buf.fill(0);
                            unpack_bits(scan, &mut row_buf)?;
                            for (x, px) in dst.iter_mut().enumerate() {
                                *px = row_buf[x * 2];
                            }
                        }
                    }
                }
            }
        }
        other => return Err(format!("unsupported PSD compression {other}")),
    }

    let mut rgba = vec![255u8; pixels * 4];
    let (px_chunks, _) = rgba.as_chunks_mut::<4>();
    for (i, dst) in px_chunks.iter_mut().enumerate() {
        if color_mode == 1 {
            let g = planes[0][i];
            dst[0] = g;
            dst[1] = g;
            dst[2] = g;
            dst[3] = if channels >= 2 { planes[1][i] } else { 255 };
        } else {
            dst[0] = planes[0][i];
            dst[1] = if used_channels >= 2 { planes[1][i] } else { 0 };
            dst[2] = if used_channels >= 3 { planes[2][i] } else { 0 };
            dst[3] = if used_channels >= 4 {
                planes[3][i]
            } else {
                255
            };
        }
    }
    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "PSD image size overflow".to_owned())
}

pub(super) fn decode_dds_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    let mut cursor = Cursor::new(data);
    let dds = Dds::read(&mut cursor).map_err(|e| e.to_string())?;
    let surface = Surface::from_dds(&dds).map_err(|e| e.to_string())?;
    pixel_count(surface.width, surface.height)?;
    if surface.depth > 1 {
        return Err("volume textures are unsupported".into());
    }
    if is_float_dds_format(surface.image_format) {
        let img = surface
            .decode_layers_mipmaps_rgbaf32(0..1, 0..1)
            .map_err(|e| e.to_string())?
            .into_image()
            .map_err(|e| e.to_string())?;
        let (w, h) = (img.width(), img.height());
        let rgba = tonemap_rgba32f_to_rgba8(img.as_raw());
        RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "DDS image size overflow".to_owned())
    } else {
        surface
            .decode_layers_mipmaps_rgba8(0..1, 0..1)
            .map_err(|e| e.to_string())?
            .into_image()
            .map_err(|e| e.to_string())
    }
}

fn is_float_dds_format(fmt: DdsImageFormat) -> bool {
    matches!(
        fmt,
        DdsImageFormat::R16Float
            | DdsImageFormat::Rg16Float
            | DdsImageFormat::Rgba16Float
            | DdsImageFormat::R32Float
            | DdsImageFormat::Rg32Float
            | DdsImageFormat::Rgb32Float
            | DdsImageFormat::Rgba32Float
            | DdsImageFormat::BC6hRgbUfloat
            | DdsImageFormat::BC6hRgbSfloat
    )
}

fn check_reader_dimensions(data: &[u8], format: ImageFormat) -> Result<(), String> {
    checked_dimensions(ImageReader::with_format(Cursor::new(data), format)).map(drop)
}

fn image_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some((MAX_PIXELS as u64).saturating_mul(16));
    limits
}

fn limited_reader(data: &[u8], format: ImageFormat) -> ImageReader<Cursor<&[u8]>> {
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    reader.limits(image_limits());
    reader
}

pub(super) fn decode_hdr_format_to_rgba(
    data: &[u8],
    format: ImageFormat,
) -> Result<RgbaImage, String> {
    check_reader_dimensions(data, format)?;
    let dyn_img = limited_reader(data, format)
        .decode()
        .map_err(|e| e.to_string())?;
    let rgba32f = dyn_img.into_rgba32f();
    let (w, h) = (rgba32f.width(), rgba32f.height());
    let rgba = tonemap_rgba32f_to_rgba8(rgba32f.as_raw());
    RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "HDR image size overflow".to_owned())
}

pub(super) fn decode_tiff_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    check_reader_dimensions(data, ImageFormat::Tiff)?;
    let dyn_img = limited_reader(data, ImageFormat::Tiff)
        .decode()
        .map_err(|e| e.to_string())?;
    Ok(dyn_img.into_rgba8())
}

fn tonemap_rgba32f_to_rgba8(raw: &[f32]) -> Vec<u8> {
    let mut out = vec![0u8; raw.len()];
    let tonemap_pixel = |px: &[f32; 4], dst: &mut [u8; 4]| {
        for (c, d) in px[..3].iter().zip(&mut dst[..3]) {
            let v = if c.is_finite() && *c > 0.0 { *c } else { 0.0 };
            let mapped = v / (1.0 + v);
            let srgb = mapped.powf(1.0 / 2.2).clamp(0.0, 1.0);
            *d = (srgb * 255.0 + 0.5) as u8;
        }
        let a = if px[3].is_finite() {
            px[3].clamp(0.0, 1.0)
        } else {
            1.0
        };
        dst[3] = (a * 255.0 + 0.5) as u8;
    };
    const PAR_THRESHOLD: usize = 16_384;
    if raw.len() >= PAR_THRESHOLD {
        raw.par_chunks_exact(4096)
            .zip(out.par_chunks_exact_mut(4096))
            .for_each(|(src_chunk, dst_chunk)| {
                for (px, dst) in src_chunk
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_chunk.as_chunks_mut::<4>().0.iter_mut())
                {
                    tonemap_pixel(px, dst);
                }
            });
        let rem = raw.len() % 4096;
        if rem > 0 {
            let start = raw.len() - rem;
            for (px, dst) in raw[start..]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(out[start..].as_chunks_mut::<4>().0.iter_mut())
            {
                tonemap_pixel(px, dst);
            }
        }
    } else {
        for (px, dst) in raw
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            tonemap_pixel(px, dst);
        }
    }
    out
}

fn unpack_bits(src: &[u8], dst: &mut [u8]) -> Result<(), String> {
    let mut si = 0usize;
    let mut di = 0usize;
    while di < dst.len() && si < src.len() {
        let header = src[si] as i8;
        si += 1;
        if header >= 0 {
            let count = (header as usize) + 1;
            if si + count > src.len() {
                return Err("truncated PackBits literal".into());
            }
            let take = count.min(dst.len() - di);
            dst[di..di + take].copy_from_slice(&src[si..si + take]);
            si += count;
            di += take;
        } else if header != -128 {
            let count = ((-i16::from(header)) as usize) + 1;
            if si >= src.len() {
                return Err("truncated PackBits repeat".into());
            }
            let val = src[si];
            si += 1;
            let take = count.min(dst.len() - di);
            dst[di..di + take].fill(val);
            di += take;
        }
    }
    Ok(())
}
