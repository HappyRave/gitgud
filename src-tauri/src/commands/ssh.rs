use gitgud_core::remote_url::SshTarget;
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::ssh::{HostKey, Ssh, SshKey, SshOverview, SshTest};
use tauri::{AppHandle, Manager, Runtime};

fn ssh_for<R: Runtime>(app: &AppHandle<R>) -> Result<Ssh, Error> {
    Ssh::for_git(&*app.state::<Session>().git()?)
}

session_cmd!(ssh_overview(id: Option<u32>) -> SshOverview => |s| s.ssh_overview(id));

#[tauri::command]
pub async fn ssh_test<R: Runtime>(
    app: AppHandle<R>,
    target: SshTarget,
    key: Option<String>,
) -> Result<SshTest, Error> {
    crate::blocking(app, move |app| ssh_for(app)?.test(&target, key.as_deref())).await
}

#[tauri::command]
pub async fn ssh_scan_host<R: Runtime>(
    app: AppHandle<R>,
    target: SshTarget,
) -> Result<Vec<HostKey>, Error> {
    crate::blocking(app, move |app| ssh_for(app)?.scan(&target)).await
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SshConfigOp {
    TrustHost {
        target: SshTarget,
        lines: Vec<String>,
    },
    UseKey {
        host: String,
        key: String,
    },
}

#[tauri::command]
pub async fn ssh_configure<R: Runtime>(app: AppHandle<R>, op: SshConfigOp) -> Result<(), Error> {
    crate::blocking(app, move |app| match op {
        SshConfigOp::TrustHost { target, lines } => ssh_for(app)?.trust(&target, &lines),
        SshConfigOp::UseKey { host, key } => ssh_for(app)?.use_key(&host, &key),
    })
    .await
}

#[tauri::command]
pub async fn ssh_generate<R: Runtime>(
    app: AppHandle<R>,
    name: String,
    comment: String,
) -> Result<SshKey, Error> {
    crate::blocking(app, move |app| ssh_for(app)?.generate(&name, &comment)).await
}
