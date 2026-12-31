# 03 — Unity & Media Pipelines

## Crate Responsibility Split

| Crate | Owns | Does Not Own |
|---|---|---|
| `gitgud-media` | Image/DDS/EXR/HDR/TIFF decoding, Symphonia audio decode & WAV transcode, video metadata, WOFF2/TTF/OTF font inspection, CSV/TSV/JSON tables, `DiskCache`, `open_copies`, `preview::{file_bytes, file_mime, file_stamp, local_file}` | Any Unity YAML or `.meta` parsing |
| `gitgud-unity` | DoS-hardened YAML loader, `asset_info::unity_asset_info`, GUID index, 3-way `unity_merge`, Smart Merge setup, 3D scene/prefab/mesh/terrain extraction, `integrity`, `partial_lfs` | Direct Tauri commands or UI rendering |
| `gitgud-git` | Generic `paths::extension_lower`, plus `unity_meta.rs` / `unity_scan.rs` (kept here deliberately so `.meta` pairing stays atomic with staging/hunk operations) | Heavy YAML tree merging or image/3D decoding |

## `gitgud-media` Pipeline

- **Bounded decoding (`image/decode.rs`, `font.rs`, `audio.rs`):**
  - Image decoders validate dimensions and apply explicit memory limits (`image_limits()` / `limited_reader`) before allocating pixel buffers for TGA, PSD, EXR, HDR, and TIFF.
  - Small non-web formats decoded in Rust are cached as `Prepared::Shown` returning `PreviewTexture::Original`.
  - WOFF2 decompression uses `brotli-decompressor` with explicit table/size validation.
  - Audio uses `symphonia` narrowed to only the supported codecs/formats (`aac`, `adpcm`, `aiff`, `alac`, `caf`, `flac`, `id3v1`, `id3v2`, `isomp4`, `mp3`, `ogg`, `pcm`, `vorbis`, `wav`, `opt-simd`) rather than `features = ["all"]`. Non-finite samples are clamped to `0.0`.
- **Disk cache (`disk_cache.rs`):** LRU cache under `.git/gitgud/cache/` (1 GiB budget, keyed by `APP_VERSION`). Unreadable JSON entries are deleted on read; `NotFound` during pruning is ignored silently.
- **Open copies (`open_copies.rs`):** Materializes temporary read-only copies under a hashed subdirectory `{path_hash:08x}` for launching in external apps, rejecting dangerous extensions (`BLOCKED_OPEN_EXTS` with Windows trailing `.`/` ` trimming). Stale copies are swept on startup.
- **Internal texture helper:** `gpu_texture` is crate-private (`mod gpu_texture`), with zero-dimension guards and in-place vertical flips.

## `gitgud-unity` Pipeline

### Safe YAML Parsing (`yaml_load.rs`, `yaml_text.rs`)

- **Never** uses `YamlLoader::load_from_str`, which overflows the stack on deeply nested YAML.
- `yaml_load::load_yaml` streams documents with explicit nesting-depth limits and rejects YAML aliases/anchors.
- `yaml_text` provides zero-copy `RawUnityDoc` slicing (`split_unity_docs`, `parse_doc_header_ref`) shared by `unity_yaml.rs`, `model/yaml.rs`, `model/mesh_asset.rs`, `unity_merge/tree.rs`, and `partial_lfs/project.rs`.

### 3-Way Property Merge (`unity_merge/`)

```mermaid
flowchart LR
    Base["Base YAML"] --> Parse["yaml_load + tree.rs"]
    Yours["Yours YAML"] --> Parse
    Theirs["Theirs YAML"] --> Parse
    Parse --> Guard{"Round-trips byte-for-byte<br/>& unique fileIDs?"}
    Guard -- "No" --> Fallback["Side-pick / Smart Merge fallback"]
    Guard -- "Yes" --> Engine["engine.rs (3-way diff & row picks)"]
    Engine --> Integrity["integrity.rs (broken refs / duplicates)"]
    Integrity --> Write["Write merged YAML + draft 3D preview"]
```

- `unity_merge/engine.rs` uses `HashSet` indexing for O(N) duplicate/shifted matching and disambiguates duplicate map keys by `#occ`.
- Balanced flow collections (`{...}` / `[...]`) stay unquoted; empty maps emit `{}` / `- {}`.
- Smart Merge (`smart_merge.rs`) configures local `.git/config` and `.git/info/attributes` (never modifying tracked `.gitattributes`) using single-pass token substitution and atomic writes.

### Asset Info & Model Extraction

- `asset_info::unity_asset_info` (moved from `gitgud-media`) streams the first `64 KiB` to detect binary assets without loading multi-hundred-MB `TerrainData` blobs, counts `GameObject` documents across chunk boundaries, and reads the first object's class ID.
- `model/terrain.rs` hashes terrain assets with `xxhash_rust::xxh64`. `model/guids.rs` takes work-tree GUIDs from `GuidIndex` and opens only the `.meta` files it lacks, where `read_meta_guid_head` stops after 32 lines or `guid:`. `model/users.rs` uses case-insensitive pathspecs (`:(icase)`).

### Partial LFS (`partial_lfs/`)

Tracks which scenes, packs, and explicitly kept files a Unity developer needs locally:

- Writes `.git/gitgud/lfs-include.config` (wired via `include.path` in local `.git/config`).
- `project.rs` parses `ProjectSettings/EditorBuildSettings.asset` (`m_Scenes`) and `Library/LastSceneManagerSetup.txt` (`sceneSetups`) via `yaml_load::load_yaml`.
- `listing.rs` scans assets in parallel; `walk.rs` strips UTF-8 BOMs and carries a 64-byte overlap window across chunks; `state.rs` sanitizes saved state on write.
- Auto-downloads stop for user confirmation above `ASK_ABOVE` (`500 MiB`; `GITGUD_LFS_ASK_ABOVE` overrides in debug).
