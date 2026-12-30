use gitgud_core::asset_info::UnityAssetInfo;
use gitgud_core::compare::Point;
use gitgud_core::integrity::UnityIntegrityIssue;
use gitgud_core::repo_setup::UnityRepoSetupStatus;
use gitgud_core::session::{Opened, Remerged};
use gitgud_core::unity::MetaIssue;
use gitgud_core::unity_merge::{MergeCheck, MergeOffer, PropertyMerge, RowPick};
use gitgud_core::unity_yaml::UnityYamlDiff;
use gitgud_core::worktree::Side;

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UnityDiffTarget {
    Worktree { side: Side },
    Commit { commit: String },
    Compare { from: Point, to: Point },
}

session_cmd!(unity_meta_issues(id: u32) -> Vec<MetaIssue> => |s| s.unity_meta_issues(id));
session_cmd!(unity_setup_and_remerge(id: u32) -> Remerged => |s| s.unity_setup_and_remerge(id, None));
session_cmd!(unity_remerge_conflicts(id: u32) -> Opened => |s| s.unity_remerge_conflicts(id));
session_cmd!(unity_confirm_verify(
    id: u32,
    path: String,
    file_id: Option<String>,
    property: Option<String>,
    confirmed: bool
) -> Opened => |s| s.unity_confirm_verify(id, &path, file_id.as_deref(), property.as_deref(), confirmed));
session_cmd!(unity_check_open_assets(id: u32, range: String) -> bool => |s| s.unity_check_open_assets(id, &range));
session_cmd!(unity_diff(id: u32, target: UnityDiffTarget, path: String) -> UnityYamlDiff => |s| match target {
    UnityDiffTarget::Worktree { side } => s.worktree_unity_diff(id, &path, side),
    UnityDiffTarget::Commit { commit } => s.commit_unity_diff(id, &commit, &path),
    UnityDiffTarget::Compare { from, to } => s.compare_unity_diff(id, &from, &to, &path),
});
session_cmd!(file_stamp(id: u32, path: String) -> String => |s| s.file_stamp(id, &path));
session_cmd!(unity_asset_info(id: u32, path: String, version: gitgud_core::image::Version) -> UnityAssetInfo => |s| {
    s.unity_asset_info(id, &path, &version)
});
#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityRepoSetupApply {
    pub write_gitignore: bool,
    pub write_gitattributes: bool,
}

session_cmd!(property_merge_offer(id: u32, path: String) -> MergeOffer => |s| s.property_merge_offer(id, &path));
session_cmd!(property_merge(id: u32, path: String) -> PropertyMerge => |s| s.property_merge(id, &path));
session_cmd!(property_merge_validate(id: u32, path: String, picks: Vec<RowPick>, draft: bool) -> MergeCheck => |s| {
    if draft {
        s.property_merge_draft(id, &path, &picks)
    } else {
        s.property_merge_check(id, &path, &picks)
    }
});
session_cmd!(unity_post_merge_check(id: u32, paths: Vec<String>) -> Vec<UnityIntegrityIssue> => |s| {
    s.unity_post_merge_check(id, &paths)
});
session_cmd!(unity_repo_setup(id: u32, apply: Option<UnityRepoSetupApply>) -> UnityRepoSetupStatus => |s| match apply {
    Some(a) => s.unity_apply_repo_setup(id, a.write_gitignore, a.write_gitattributes),
    None => s.unity_repo_setup_status(id),
});
