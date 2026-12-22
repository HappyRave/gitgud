use image::{Rgba, RgbaImage, imageops::FilterType};
use rayon::prelude::*;
use serde_json::json;

use super::mesh_asset::{GlbBuffers, INDICES, VERTICES, f32_bytes};
use super::terrain::TerrainData;

/// The most heightmap samples drawn along a side: a 2049 heightmap is thinned to 513.
pub(crate) const MAX_GRID: usize = 513;

/// Sample indices along a side of `n` samples, every `step`, the last one always in.
fn samples(n: usize, step: usize) -> Vec<usize> {
    let mut out: Vec<usize> = (0..n).step_by(step).collect();
    if out.last() != Some(&(n - 1)) {
        out.push(n - 1);
    }
    out
}

/// The terrain as GLB: its heightmap as a grid mesh in three.js's space (x mirrored),
/// textured with `texture` (PNG) when given.
pub(crate) fn terrain_glb(t: &TerrainData, name: &str, texture: Option<&[u8]>) -> Vec<u8> {
    let step = (t.width.max(t.depth) - 1).div_ceil(MAX_GRID - 1).max(1);
    let (xs, zs) = (samples(t.width, step), samples(t.depth, step));
    let cell = [
        t.size[0] / (t.width - 1) as f32,
        t.size[2] / (t.depth - 1) as f32,
    ];
    let mut positions = Vec::with_capacity(xs.len() * zs.len() * 3);
    let mut normals = Vec::with_capacity(positions.capacity());
    let mut uvs = Vec::with_capacity(xs.len() * zs.len() * 2);
    for &z in &zs {
        for &x in &xs {
            let h = |x: usize, z: usize| t.height(x, z) * t.size[1];
            positions.extend([-(x as f32 * cell[0]), h(x, z), z as f32 * cell[1]]);
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(t.width - 1));
            let (z0, z1) = (z.saturating_sub(1), (z + 1).min(t.depth - 1));
            let dx = if x1 > x0 && cell[0].is_finite() && cell[0] > 0.0 {
                (h(x1, z) - h(x0, z)) / ((x1 - x0) as f32 * cell[0])
            } else {
                0.0
            };
            let dz = if z1 > z0 && cell[1].is_finite() && cell[1] > 0.0 {
                (h(x, z1) - h(x, z0)) / ((z1 - z0) as f32 * cell[1])
            } else {
                0.0
            };
            // Unity's normal is (-dx, 1, -dz); mirroring x flips its x.
            let len = (dx * dx + 1.0 + dz * dz).sqrt();
            normals.extend([dx / len, 1.0 / len, -dz / len]);
            uvs.extend([
                x as f32 / (t.width - 1) as f32,
                1.0 - z as f32 / (t.depth - 1) as f32,
            ]);
        }
    }
    let row = xs.len() as u32;
    let mut indices = Vec::with_capacity((xs.len() - 1) * (zs.len() - 1) * 6);
    for j in 0..zs.len() as u32 - 1 {
        for i in 0..row - 1 {
            let a = j * row + i;
            let (b, c, d) = (a + 1, a + row, a + row + 1);
            // Seen from above in three.js's space, these wind counter-clockwise.
            indices.extend([a, b, c, b, d, c]);
        }
    }

    let mut buf = GlbBuffers::default();
    let count = positions.len() / 3;
    let pos = buf.positions(&positions);
    let nor = buf.accessor(
        f32_bytes(&normals),
        json!({ "componentType": 5126, "count": count, "type": "VEC3" }),
        VERTICES,
    );
    let uv = buf.accessor(
        f32_bytes(&uvs),
        json!({ "componentType": 5126, "count": count, "type": "VEC2" }),
        VERTICES,
    );
    let idx = buf.accessor(
        indices.iter().flat_map(|i| i.to_le_bytes()).collect(),
        json!({ "componentType": 5125, "count": indices.len(), "type": "SCALAR" }),
        INDICES,
    );
    let mut material = json!({ "name": name, "pbrMetallicRoughness": { "metallicFactor": 0.0, "roughnessFactor": 1.0 } });
    let mut extra = serde_json::Map::new();
    if let Some(png) = texture {
        let view = buf.view(png.to_vec(), None);
        material["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0 });
        extra.insert(
            "images".into(),
            json!([{ "bufferView": view, "mimeType": "image/png" }]),
        );
        extra.insert(
            "samplers".into(),
            json!([{ "magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071 }]),
        );
        extra.insert("textures".into(), json!([{ "source": 0, "sampler": 0 }]));
    }
    let mut gltf = json!({
        "asset": { "version": "2.0", "generator": "gitgud" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": name, "mesh": 0 }],
        "meshes": [{ "name": name, "primitives": [{
            "attributes": { "POSITION": pos, "NORMAL": nor, "TEXCOORD_0": uv },
            "indices": idx,
            "material": 0,
        }] }],
        "materials": [material],
    });
    for (k, v) in extra {
        gltf[k] = v;
    }
    buf.finish(gltf)
}

/// A layer texture ready to sample: shrunk so one tile has about as many texels as the
/// baked image gives it, so distant tiles average out instead of shimmering.
struct Sampler {
    image: RgbaImage,
    tile: [f32; 2],
    offset: [f32; 2],
    tint: [f32; 3],
}

impl Sampler {
    /// The colour at terrain position (`x`, `z`) metres.
    fn at(&self, x: f32, z: f32) -> [f32; 3] {
        let (w, h) = self.image.dimensions();
        let u = ((x + self.offset[0]) / self.tile[0]).rem_euclid(1.0) * w as f32 - 0.5;
        // Image rows run top down; a tile's v runs bottom up.
        let v = (1.0 - ((z + self.offset[1]) / self.tile[1]).rem_euclid(1.0)) * h as f32 - 0.5;
        let c = bilinear(&self.image, u, v, true);
        [
            c[0] * self.tint[0],
            c[1] * self.tint[1],
            c[2] * self.tint[2],
        ]
    }
}

/// `image` at fractional pixel (`x`, `y`), wrapping or clamping at the edges; 0 to 255 per channel.
fn bilinear(image: &RgbaImage, x: f32, y: f32, wrap: bool) -> [f32; 4] {
    let (w, h) = (image.width() as i64, image.height() as i64);
    let fix = |i: i64, n: i64| if wrap { i.rem_euclid(n) } else { i.clamp(0, n - 1) } as u32;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let mut out = [0.0; 4];
    for (dx, dy, wgt) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let p: &Rgba<u8> = image.get_pixel(fix(x0 as i64 + dx, w), fix(y0 as i64 + dy, h));
        for (o, c) in out.iter_mut().zip(p.0) {
            *o += f32::from(c) * wgt;
        }
    }
    out
}

/// Layer `layer`'s texture no bigger than one tile covers in a `size` px bake (at most
/// 1024 px), so a layer is shrunk as soon as it is decoded.
pub(crate) fn fit_layer(t: &TerrainData, layer: usize, img: RgbaImage, size: u32) -> RgbaImage {
    let per_metre = size as f32 / t.size[0].max(t.size[2]).max(f32::EPSILON);
    let tile = t.layers[layer].tile;
    let want = (tile[0].max(tile[1]) * per_metre)
        .round()
        .clamp(1.0, 1024.0) as u32;
    if want < img.width().max(img.height()) {
        image::imageops::resize(&img, want, want, FilterType::Triangle)
    } else {
        img
    }
}

/// The terrain's painted layers blended into one `size` × `size` image, top row at the
/// terrain's far edge (z at its largest), for the mesh's UVs. `textures[i]` is layer i's
/// colour texture, decoded; a layer without one paints grey.
pub(crate) fn bake(t: &TerrainData, textures: Vec<Option<RgbaImage>>, size: u32) -> RgbaImage {
    let mut textures = textures.into_iter();
    let samplers: Vec<Sampler> = t
        .layers
        .iter()
        .enumerate()
        .map(|(i, layer)| {
            let image = match textures.next().flatten() {
                Some(img) => fit_layer(t, i, img, size),
                None => RgbaImage::from_pixel(1, 1, Rgba([128, 128, 128, 255])),
            };
            Sampler {
                image,
                tile: [layer.tile[0].max(0.01), layer.tile[1].max(0.01)],
                offset: layer.offset,
                tint: layer.tint,
            }
        })
        .collect();
    let mut out = RgbaImage::new(size, size);
    out.par_chunks_mut(size as usize * 4)
        .enumerate()
        .for_each(|(py, row)| {
            let v = 1.0 - (py as f32 + 0.5) / size as f32;
            for px in 0..size as usize {
                let u = (px as f32 + 0.5) / size as f32;
                let (x, z) = (u * t.size[0], v * t.size[2]);
                let mut color = [0.0f32; 3];
                let mut total = 0.0;
                for (chunk_idx, chunk) in samplers.chunks(4).enumerate() {
                    let Some(alpha) = t.alpha.get(chunk_idx) else {
                        break;
                    };
                    // Alpha maps are stored bottom row first: row r is at v = r / height.
                    let alphas = bilinear(
                        alpha,
                        u * alpha.width() as f32 - 0.5,
                        v * alpha.height() as f32 - 0.5,
                        false,
                    );
                    for (ch, s) in chunk.iter().enumerate() {
                        let a = alphas[ch] / 255.0;
                        if a <= 0.0 {
                            continue;
                        }
                        let c = s.at(x, z);
                        for k in 0..3 {
                            color[k] += c[k] * a;
                        }
                        total += a;
                    }
                }
                if total <= 0.0 {
                    color = samplers.first().map_or([128.0; 3], |s| s.at(x, z));
                    total = 1.0;
                }
                let p = &mut row[px * 4..px * 4 + 4];
                for k in 0..3 {
                    p[k] = (color[k] / total).round().clamp(0.0, 255.0) as u8;
                }
                p[3] = 255;
            }
        });
    out
}

#[cfg(test)]
mod tests {
    use super::super::terrain::Layer;
    use super::*;

    fn terrain(width: usize, heights: Vec<f32>) -> TerrainData {
        TerrainData {
            width,
            depth: heights.len() / width,
            size: [10.0, 100.0, 20.0],
            heights,
            layers: Vec::new(),
            alpha: Vec::new(),
            missing: Vec::new(),
        }
    }

    fn accessor_floats(glb: &[u8], ix: usize) -> Vec<f32> {
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        let bin = &glb[20 + json_len + 8..];
        let a = &json["accessors"][ix];
        let view = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let off = view["byteOffset"].as_u64().unwrap() as usize;
        let len = view["byteLength"].as_u64().unwrap() as usize;
        bin[off..off + len]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect()
    }

    #[test]
    fn draws_the_heightmap_mirrored_into_three_space_facing_up() {
        // 2 × 3 samples, rows along z; the far row is raised.
        let t = terrain(2, vec![0.0, 0.0, 0.0, 0.0, 0.5, 0.5]);
        let glb = terrain_glb(&t, "Island", None);
        assert_eq!(&glb[0..4], b"glTF");
        let pos = accessor_floats(&glb, 0);
        assert_eq!(pos.len(), 6 * 3);
        assert_eq!(&pos[0..3], [0.0, 0.0, 0.0]);
        assert_eq!(&pos[3..6], [-10.0, 0.0, 0.0], "x mirrored");
        assert_eq!(
            &pos[12..15],
            [0.0, 50.0, 20.0],
            "far row raised to half the height"
        );
        let normals = accessor_floats(&glb, 1);
        assert!(normals.chunks(3).all(|n| n[1] > 0.0), "normals point up");
        let uv = accessor_floats(&glb, 2);
        assert_eq!(&uv[0..2], [0.0, 1.0]);
        assert_eq!(&uv[10..12], [1.0, 0.0]);
    }

    #[test]
    fn thins_big_heightmaps_to_the_grid_limit() {
        let n = 1025;
        let t = terrain(n, vec![0.0; n * n]);
        let pos = accessor_floats(&terrain_glb(&t, "Big", None), 0);
        assert_eq!(pos.len() / 3, MAX_GRID * MAX_GRID);
        assert_eq!(pos[(MAX_GRID - 1) * 3], -10.0, "the last sample stays in");
    }

    #[test]
    fn a_layer_is_shrunk_to_what_one_tile_covers() {
        let mut t = terrain(2, vec![0.0; 4]);
        t.size = [100.0, 1.0, 100.0];
        t.layers = vec![Layer {
            texture: Some("a.png".into()),
            tile: [10.0, 10.0],
            offset: [0.0, 0.0],
            tint: [1.0; 3],
        }];
        let fitted = fit_layer(&t, 0, RgbaImage::new(2048, 2048), 1000);
        assert_eq!(fitted.dimensions(), (100, 100), "a tile is 10 m of 100 m");
        let small = RgbaImage::from_pixel(16, 8, Rgba([1, 2, 3, 4]));
        assert_eq!(fit_layer(&t, 0, small.clone(), 1000), small, "never grown");
    }

    #[test]
    fn bakes_layers_by_their_alpha_maps_and_tiling() {
        let mut t = terrain(2, vec![0.0; 4]);
        t.size = [10.0, 1.0, 10.0];
        let red = RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
        let blue = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
        t.layers = vec![
            Layer {
                texture: Some("r.png".into()),
                tile: [5.0, 5.0],
                offset: [0.0, 0.0],
                tint: [1.0; 3],
            },
            Layer {
                texture: Some("b.png".into()),
                tile: [5.0, 5.0],
                offset: [0.0, 0.0],
                tint: [1.0, 1.0, 0.5],
            },
        ];
        // Bottom row (near z = 0) all red, top row all blue.
        let mut alpha = RgbaImage::new(2, 2);
        for x in 0..2 {
            alpha.put_pixel(x, 0, Rgba([255, 0, 0, 0]));
            alpha.put_pixel(x, 1, Rgba([0, 255, 0, 0]));
        }
        t.alpha = vec![alpha];
        let out = bake(&t, vec![Some(red), Some(blue)], 8);
        assert_eq!(
            out.get_pixel(0, 7).0,
            [255, 0, 0, 255],
            "near edge red (bottom of the image)"
        );
        assert_eq!(
            out.get_pixel(0, 0).0,
            [0, 0, 128, 255],
            "far edge blue, tinted"
        );
        let mid = out.get_pixel(4, 4).0;
        assert!(mid[0] > 0 && mid[2] > 0, "blended in between: {mid:?}");
    }
}
