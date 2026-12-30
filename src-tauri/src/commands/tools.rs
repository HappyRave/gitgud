use std::path::Path;
use std::sync::{Arc, Mutex};

use gitgud_core::agent_setup::AgentTarget;
use gitgud_core::ai::{AiProviderStatus, detect_ai_providers};
use gitgud_core::caches::{CacheStats, RepoCache};
use gitgud_core::composition::Composition;
use gitgud_core::config::RepoConfigHealth;
use gitgud_core::disk_space::DiskSpace;
use gitgud_core::launch::{self, Editor, Finder, LaunchTools, Terminal};
use gitgud_core::library::LibraryStore;
use gitgud_core::repo::Error;
use gitgud_core::session::{Session, TimingSample};
use gitgud_core::sync::lock;
use gitgud_core::traffic::{RepoTraffic, traffic};
use gitgud_core::vitals::{Vitals, VitalsSample};
use tauri::{AppHandle, Manager, Runtime, State};

/// Cached machine-level terminal/editor discovery (`Finder::system`), refreshed on demand by `launch_tools`.
#[derive(Default)]
pub struct ToolsCache(Mutex<Option<Arc<Finder>>>);

impl ToolsCache {
    fn get(&self) -> Arc<Finder> {
        if let Some(cached) = lock(&self.0).clone() {
            return cached;
        }
        let fresh = Arc::new(Finder::system());
        lock(&self.0).get_or_insert(fresh).clone()
    }

    fn refresh(&self) -> Arc<Finder> {
        let fresh = Arc::new(Finder::system());
        *lock(&self.0) = Some(fresh.clone());
        fresh
    }
}

/// The repository to open at start-up, from `GITGUD_OPEN`.
#[tauri::command]
pub async fn launch_path() -> Option<String> {
    std::env::var("GITGUD_OPEN").ok().filter(|p| !p.is_empty())
}

/// Draws the whole interface at `percent` of its size, the window's smallest size growing along.
#[tauri::command]
pub async fn set_text_size<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    percent: u16,
) -> Result<(), Error> {
    if !(50..=200).contains(&percent) {
        return Err(Error::Refused(format!(
            "{percent} % isn't a text size gitgud can draw (50–200 %)."
        )));
    }
    let scale = f64::from(percent) / 100.0;
    let failed = |e: tauri::Error| Error::Refused(format!("Couldn't change the text size: {e}"));
    window.set_zoom(scale).map_err(failed)?;
    let config = window.config();
    let least = config
        .app
        .windows
        .iter()
        .find(|w| w.label == window.label())
        .and_then(|w| w.min_width.zip(w.min_height));
    window
        .set_min_size(least.map(|(w, h)| tauri::LogicalSize::new(w * scale, h * scale)))
        .map_err(failed)
}

#[tauri::command]
pub async fn open_external_url<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), Error> {
    crate::blocking(app, move |_| launch::open_external_url(&url)).await
}

/// A Windows notification, for the overlap radar's heads-up while gitgud is in the background.
#[tauri::command]
pub async fn notify<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    body: String,
) -> Result<(), Error> {
    crate::blocking(app, move |app| {
        use tauri_plugin_notification::NotificationExt;
        app.notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|e| Error::Refused(format!("cannot show a notification: {e}")))
    })
    .await
}

#[tauri::command]
pub async fn recent_timings(session: State<'_, Session>) -> Result<Vec<TimingSample>, Error> {
    Ok(session.recent_timings())
}

#[derive(Debug, serde::Serialize, specta::Type)]
pub struct VitalsNews {
    pub samples: Vec<VitalsSample>,
    /// What gitgud moved per repo, today and this month.
    pub traffic: Vec<RepoTraffic>,
}

/// gitgud's load since the sample taken at `since` (Unix milliseconds), 0 for the whole last
/// hour. The first call starts the sampling.
#[tauri::command]
pub async fn vitals<R: Runtime>(app: AppHandle<R>, since: u64) -> Result<VitalsNews, Error> {
    crate::blocking(app, move |app| {
        let vitals = app.state::<Vitals>();
        let handle = app.clone();
        vitals
            .record(move || {
                handle
                    .get_webview_window("main")
                    .is_some_and(|w| !w.is_minimized().unwrap_or(false))
            })
            .map_err(Error::Read)?;
        Ok(VitalsNews {
            samples: vitals.since(since),
            traffic: traffic().repos(),
        })
    })
    .await
}

session_cmd!(repo_composition(id: u32) -> Composition => |s| s.composition(id));
session_cmd!(repo_disk_space(id: u32) -> DiskSpace => |s| s.disk_space(id));

#[tauri::command]
pub async fn launch_tools<R: Runtime>(app: AppHandle<R>) -> Result<LaunchTools, Error> {
    crate::blocking(app, |app| Ok(app.state::<ToolsCache>().refresh().tools())).await
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CacheKind {
    Unity,
    Preview,
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ConfigFix {
    Clean {
        set_bitbucket_access: Option<bool>,
    },
    Optimize {
        many_files: Option<bool>,
        fsmonitor: Option<bool>,
    },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LaunchTarget {
    Reveal,
    Terminal { terminal: Terminal },
    Editor { editor: Editor },
}

#[tauri::command]
pub async fn launch_in_repo<R: Runtime>(
    app: AppHandle<R>,
    root: String,
    path: Option<String>,
    target: LaunchTarget,
) -> Result<(), Error> {
    crate::blocking(app, move |app| {
        let root_path = launch::launch_root(&root)?;
        if !app.state::<Session>().knows_root(&root_path)
            && !app.state::<LibraryStore>().knows_root(&root_path)
        {
            return Err(Error::Refused(format!(
                "{root} isn't an open or Library repository"
            )));
        }
        match target {
            LaunchTarget::Reveal => launch::reveal_in_repo(&root, path.as_deref()),
            LaunchTarget::Terminal { terminal } => {
                let finder = app.state::<ToolsCache>().get();
                launch::open_terminal_in_repo(&finder, terminal, &root, path.as_deref())
            }
            LaunchTarget::Editor { editor } => {
                let finder = app.state::<ToolsCache>().get();
                launch::open_editor_in_repo(&finder, &editor, &root, path.as_deref())
            }
        }
    })
    .await
}

session_cmd!(cache_stats(id: u32) -> CacheStats => |s| s.cache_stats(id));
session_cmd!(clear_cache(id: u32, kind: CacheKind) -> CacheStats => |s| match kind {
    CacheKind::Unity => s.clear_unity_caches(id),
    CacheKind::Preview => s.clear_preview_cache(id),
});
session_cmd!(repo_caches(roots: Vec<String>) -> Vec<RepoCache> => |s| {
    let roots: Vec<_> = roots.into_iter().map(std::path::PathBuf::from).collect();
    Ok(s.repo_caches(&roots))
});
session_cmd!(clear_repo_caches(root: String) -> RepoCache => |s| s.clear_caches_at(Path::new(&root)));
session_cmd!(ai_providers() -> AiProviderStatus => |_s| Ok(detect_ai_providers()));
session_cmd!(ai_draft_commit_message(id: u32, provider: Option<String>) -> String => |s| {
    s.ai_draft_commit_message(id, provider.as_deref())
});
session_cmd!(agent_setup(id: u32, target: AgentTarget, with_hooks: Option<bool>) -> String => |s| {
    s.agent_setup(id, target, with_hooks.unwrap_or(false))
});
session_cmd!(repo_config_health(id: u32) -> RepoConfigHealth => |s| s.repo_config_health(id));
session_cmd!(fix_repo_config(id: u32, fix: ConfigFix) -> RepoConfigHealth => |s| match fix {
    ConfigFix::Clean { set_bitbucket_access } => {
        s.clean_repo_config(id, set_bitbucket_access.unwrap_or(true))
    }
    ConfigFix::Optimize { many_files, fsmonitor } => {
        s.optimize_repo_git_config(id, many_files, fsmonitor)
    }
});
