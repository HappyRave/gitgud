use gitgud_core::audio::AudioInfo;
use gitgud_core::font::FontInfo;
use gitgud_core::image::Version;
use gitgud_core::launch::open_in_default_app;
use gitgud_core::model::{ClipCurves, DataTables, MaterialView, ModelInfo, SpriteSheet};
use gitgud_core::repo::Error;
use gitgud_core::session::{Session, WarmSide};
use gitgud_core::video::VideoInfo;
use tauri::State;

#[tauri::command]
pub async fn warm_textures(
    session: State<'_, Session>,
    id: u32,
    sides: Vec<WarmSide>,
    max: u32,
    bc: bool,
) -> Result<(), Error> {
    session.warm_textures(id, sides, max, bc)
}

session_cmd!(model_info(id: u32, path: String, version: Version, fetch: Option<bool>) -> std::sync::Arc<ModelInfo> => |s| {
    s.model_info(id, &path, &version, fetch.unwrap_or(true))
});
#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AssetKind {
    Clip,
    Material,
}

session_cmd!(clip_curves(id: u32, path: String, before: Option<Version>, after: Version) -> ClipCurves => |s| {
    s.clip_curves(id, &path, before.as_ref(), &after)
});
session_cmd!(asset_users(id: u32, kind: AssetKind, path: String, version: Version) -> Vec<String> => |s| match kind {
    AssetKind::Clip => s.clip_users(id, &path, &version),
    AssetKind::Material => s.material_users(id, &path, &version),
});
session_cmd!(sprite_sheet(id: u32, texture: String, before: Option<Version>, after: Version) -> SpriteSheet => |s| {
    s.sprite_sheet(id, &texture, before.as_ref(), &after)
});
session_cmd!(video_info(id: u32, path: String, version: Version) -> VideoInfo => |s| s.video_info(id, &path, &version));
session_cmd!(data_tables(id: u32, path: String, before: Option<Version>, after: Version) -> DataTables => |s| {
    s.data_tables(id, &path, before.as_ref(), &after)
});
session_cmd!(audio_info(id: u32, path: String, version: Version) -> AudioInfo => |s| s.audio_info(id, &path, &version));
session_cmd!(material_view(id: u32, path: String, version: Version) -> MaterialView => |s| s.material_view(id, &path, &version));
session_cmd!(font_info(id: u32, path: String, version: Version, face: Option<u32>) -> FontInfo => |s| {
    s.font_info(id, &path, &version, face.unwrap_or(0))
});

// Writes `path` at `version` to a temp copy and opens it in its default app.
session_cmd!(open_version(id: u32, path: String, version: Version, label: String) -> String => |s| {
    let copy = s.open_copy(id, &path, &version, &label)?;
    open_in_default_app(&copy)?;
    Ok(copy.to_string_lossy().into_owned())
});
