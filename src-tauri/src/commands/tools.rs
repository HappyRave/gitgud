use std::path::Path;
use std::sync::{Arc, Mutex};

use gitgud_core::agent_setup::AgentTarget;
use gitgud_core::ai::{AiProviderStatus, detect_ai_providers};
use gitgud_core::app_stats::{AppStats, ProcessMonitor};
use gitgud_core::caches::{CacheStats, RepoCache};
use gitgud_core::config::RepoConfigHealth;
use gitgud_core::launch::{self, Editor, Finder, LaunchTools, Terminal};
use gitgud_core::repo::Error;
use gitgud_core::session::{Session, TimingSample};
use gitgud_core::sync::lock;
use tauri::{AppHandle, Manager, Runtime, State};

#[derive(Default)]
pub struct Monitor(pub(crate) Mutex<Option<ProcessMonitor>>);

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

#[tauri::command]
pub async fn app_stats<R: Runtime>(app: AppHandle<R>) -> Result<AppStats, Error> {
    crate::blocking(app, |app| {
        let monitor = app.state::<Monitor>();
        let mut slot = lock(&monitor.0);
        if slot.is_none() {
            *slot = Some(ProcessMonitor::new(std::process::id()).map_err(Error::Read)?);
        }
        Ok(slot.as_mut().expect("set above").sample())
    })
    .await
}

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
    crate::blocking(app, move |app| match target {
        LaunchTarget::Reveal => launch::reveal_in_repo(&root, path.as_deref()),
        LaunchTarget::Terminal { terminal } => {
            let finder = app.state::<ToolsCache>().get();
            launch::open_terminal_in_repo(&finder, terminal, &root, path.as_deref())
        }
        LaunchTarget::Editor { editor } => {
            let finder = app.state::<ToolsCache>().get();
            launch::open_editor_in_repo(&finder, &editor, &root, path.as_deref())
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
