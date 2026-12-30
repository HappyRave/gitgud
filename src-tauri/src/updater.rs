use std::path::Path;
use std::sync::Mutex;

use gitgud_core::jobs::{Job, JobKind, JobSpec};
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::sync::lock;
use gitgud_core::traffic::{Moved, traffic};
use semver::Version;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, State, Url};
use tauri_plugin_updater::{Update, UpdaterExt};

const RELEASES: &str = "https://github.com/HappyRave/gitgud/releases/tag/v";
/// Every installed copy since 0.1 asks this URL; the release channel must keep serving it.
const RELEASE_MANIFEST: &str =
    "https://github.com/HappyRave/gitgud/releases/latest/download/latest.json";
/// The dev channel's manifest: always the newest of dev and release (`scripts/release/publish.ts`).
const DEV_MANIFEST: &str =
    "https://github.com/HappyRave/gitgud/releases/download/channel-dev/latest.json";
/// Debug builds only: a manifest URL with `{channel}` in it, for tests against a local server.
const ENDPOINT_ENV: &str = "GITGUD_UPDATE_ENDPOINT";

/// Where updates come from (R22).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, specta::Type)]
#[serde(rename = "UpdateChannel", rename_all = "camelCase")]
pub enum Channel {
    Release,
    Dev,
}

impl Channel {
    fn name(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Dev => "dev",
        }
    }
}

/// The manifest URL for `channel`; `endpoint` (with `{channel}`) replaces the real ones.
pub fn manifest_url(channel: Channel, endpoint: Option<&str>) -> String {
    match (endpoint, channel) {
        (Some(template), _) => template.replace("{channel}", channel.name()),
        (None, Channel::Release) => RELEASE_MANIFEST.to_owned(),
        (None, Channel::Dev) => DEV_MANIFEST.to_owned(),
    }
}

fn endpoint(channel: Channel) -> Result<Url, Error> {
    let custom = if cfg!(debug_assertions) {
        std::env::var(ENDPOINT_ENV).ok()
    } else {
        None
    };
    let url = manifest_url(channel, custom.as_deref());
    Url::parse(&url).map_err(|e| Error::Refused(format!("bad update URL {url}: {e}")))
}

/// A failed check: no connection to the update server reads as unreachable.
fn check_failed(e: &tauri_plugin_updater::Error, url: &Url) -> Error {
    let offline =
        matches!(e, tauri_plugin_updater::Error::Reqwest(r) if r.is_connect() || r.is_timeout());
    check_error(offline, e, url)
}

fn check_error(offline: bool, e: &dyn std::fmt::Display, url: &Url) -> Error {
    match (offline, url.host_str()) {
        (true, Some(host)) => Error::Refused(format!("failed to connect to {host}: {e}")),
        _ => Error::Refused(format!("cannot check for updates: {e}")),
    }
}

/// Which builds a check may offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    /// A normal update.
    Newer,
    /// Going back from a newer dev build to the release (R22 S3).
    Older,
    /// Whatever the channel serves, to show it (Settings › Updates' cards).
    Any,
}

pub fn wanted(current: &Version, remote: &Version, want: Want) -> bool {
    match want {
        Want::Newer => remote > current,
        Want::Older => remote < current,
        Want::Any => true,
    }
}

/// What the newest question got for an answer, whichever order the answers come in.
struct Newest<T> {
    asked: u64,
    found: Option<T>,
}

impl<T> Newest<T> {
    const fn new() -> Self {
        Self {
            asked: 0,
            found: None,
        }
    }

    /// Numbers a question, for its `answer`.
    fn ask(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// Keeps `found`, unless another question was asked since.
    fn answer(&mut self, asked: u64, found: Option<T>) {
        if asked == self.asked {
            self.found = found;
        }
    }
}

/// The update found by the last check, kept for `update_install`.
pub struct PendingUpdate(Mutex<Newest<Update>>);

impl Default for PendingUpdate {
    fn default() -> Self {
        Self(Mutex::new(Newest::new()))
    }
}

#[derive(Serialize, Debug, PartialEq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    version: String,
    current: String,
    notes: Option<String>,
    /// A portable copy can't run the installer; it gets the release page instead.
    portable: bool,
    page: String,
    channel: Channel,
    /// Going back to an older build (leaving Dev).
    older: bool,
}

/// What a channel serves now, for Settings › Updates.
#[derive(Serialize, Debug, PartialEq, Default, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChannelHead {
    version: Option<String>,
    /// Seconds since the Unix epoch.
    date: Option<i64>,
    notes: Option<String>,
    error: Option<String>,
}

#[derive(Serialize, Debug, PartialEq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChannelHeads {
    release: ChannelHead,
    dev: ChannelHead,
    portable: bool,
}

fn exe_dir() -> Result<std::path::PathBuf, Error> {
    std::env::current_exe()
        .map_err(|e| Error::Refused(format!("gitgud's own folder is unknown: {e}")))?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| Error::Refused("gitgud's own folder is unknown".to_owned()))
}

/// An installed gitgud has the NSIS uninstaller next to it; a portable copy doesn't.
pub fn is_portable(exe_dir: &Path) -> bool {
    !exe_dir.join("uninstall.exe").is_file()
}

fn info(update: &Update, portable: bool, channel: Channel, older: bool) -> UpdateInfo {
    UpdateInfo {
        version: update.version.clone(),
        current: update.current_version.clone(),
        notes: update.body.clone().filter(|b| !b.trim().is_empty()),
        portable,
        page: format!("{RELEASES}{}", update.version),
        channel,
        older,
    }
}

async fn check<R: Runtime>(
    app: &AppHandle<R>,
    channel: Channel,
    want: Want,
) -> Result<Option<Update>, Error> {
    let url = endpoint(channel)?;
    let refused = |e: tauri_plugin_updater::Error| Error::Refused(e.to_string());
    let exiting = app.clone();
    app.updater_builder()
        .endpoints(vec![url.clone()])
        .map_err(refused)?
        .version_comparator(move |current, remote| wanted(&current, &remote.version, want))
        .on_before_exit(move || {
            // The installer ends the process without a `RunEvent::Exit`.
            crate::save_window_state(&exiting);
            crate::before_exit(&exiting);
            exiting.cleanup_before_exit();
        })
        .build()
        .map_err(refused)?
        .check()
        .await
        .map_err(|e| check_failed(&e, &url))
}

/// The newer build on `channel`, if any, or with `older` the older one to go back to. Debug builds
/// only check when asked (`manual`), so dev runs and e2e tests stay off the network.
#[tauri::command]
pub async fn update_check<R: Runtime>(
    app: AppHandle<R>,
    pending: State<'_, PendingUpdate>,
    manual: bool,
    channel: Channel,
    older: bool,
) -> Result<Option<UpdateInfo>, Error> {
    if cfg!(debug_assertions) && !manual {
        return Ok(None);
    }
    let want = if older { Want::Older } else { Want::Newer };
    let asked = lock(&pending.0).ask();
    let update = check(&app, channel, want).await?;
    let portable = is_portable(&exe_dir()?);
    let found = update.as_ref().map(|u| info(u, portable, channel, older));
    lock(&pending.0).answer(asked, update);
    Ok(found)
}

fn head(found: Result<Option<Update>, Error>) -> ChannelHead {
    match found {
        Ok(Some(u)) => ChannelHead {
            version: Some(u.version),
            date: u.date.map(|d| d.unix_timestamp()),
            notes: u.body.filter(|b| !b.trim().is_empty()),
            error: None,
        },
        Ok(None) => ChannelHead {
            error: Some("the channel has no build yet".to_owned()),
            ..ChannelHead::default()
        },
        Err(e) => ChannelHead {
            error: Some(e.to_string()),
            ..ChannelHead::default()
        },
    }
}

/// The newest build each channel serves. Nothing is kept for `update_install`. Debug builds only
/// look when asked, as `update_check`.
#[tauri::command]
pub async fn update_channels<R: Runtime>(
    app: AppHandle<R>,
    manual: bool,
) -> Result<Option<ChannelHeads>, Error> {
    if cfg!(debug_assertions) && !manual {
        return Ok(None);
    }
    let release_app = app.clone();
    let release = tauri::async_runtime::spawn(async move {
        head(check(&release_app, Channel::Release, Want::Any).await)
    });
    let dev = head(check(&app, Channel::Dev, Want::Any).await);
    Ok(Some(ChannelHeads {
        release: release
            .await
            .map_err(|e| Error::Refused(format!("the Release check stopped: {e}")))?,
        dev,
        portable: is_portable(&exe_dir()?),
    }))
}

/// Refuses while a job the user started runs: installing ends the process, and the job with it.
fn ensure_no_work(jobs: &[Job]) -> Result<(), Error> {
    let working = |j: &&Job| !j.state.ended() && !j.background && j.kind != JobKind::Update;
    match jobs.iter().find(working) {
        Some(job) => Err(Error::Refused(format!(
            "\"{}\" is still running: update once it's done",
            job.title
        ))),
        None => Ok(()),
    }
}

/// Downloads and runs the installer, which replaces gitgud and starts it again. On Windows the
/// app exits here and never returns.
#[tauri::command]
pub async fn update_install<R: Runtime>(
    app: AppHandle<R>,
    pending: State<'_, PendingUpdate>,
) -> Result<(), crate::JobError> {
    let bare = |error: Error| crate::JobError { error, job: None };
    if is_portable(&exe_dir().map_err(bare)?) {
        return Err(bare(Error::Refused(
            "portable builds cannot install updates in place".into(),
        )));
    }
    let session = app.state::<Session>();
    ensure_no_work(&session.jobs().list()).map_err(bare)?;
    let update = lock(&pending.0)
        .found
        .take()
        .ok_or_else(|| bare(Error::Refused("no update to install; check again".into())))?;
    let job = session.jobs().start(
        JobSpec::new(
            JobKind::Update,
            format!("Update gitgud to {}", update.version),
        )
        .uncancellable(),
    );
    let mut downloaded = 0u64;
    let mut shown = None;
    let downloaded = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                traffic().count(None, JobKind::Update, Moved::down(chunk as u64));
                let step = download_step(downloaded, total);
                if shown != Some(step) {
                    shown = Some(step);
                    job.progress(&download_progress(downloaded, total));
                }
            },
            || {},
        )
        .await;
    let failed =
        |e: tauri_plugin_updater::Error| Error::Refused(format!("cannot install the update: {e}"));
    let installed = match downloaded.map_err(failed) {
        Err(e) => Err(Box::new((update, e))),
        Ok(installer) => {
            let app_for_install = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let session = app_for_install.state::<Session>();
                session.wait_for_writes();
                if let Err(e) = ensure_no_work(&session.jobs().list()) {
                    return Err(Box::new((update, e)));
                }
                update
                    .install(installer)
                    .map_err(|e| Box::new((update, failed(e))))
            })
            .await
            .map_err(|e| crate::JobError {
                error: Error::Refused(format!("cannot install the update: {e}")),
                job: Some(job.id()),
            })?
        }
    };
    if let Err(e) = match installed {
        Ok(()) => Ok(()),
        Err(boxed) => {
            let (update, e) = *boxed;
            let mut slot = lock(&pending.0);
            if slot.found.is_none() {
                slot.found = Some(update);
            }
            Err(e)
        }
    } {
        let message = e.to_string();
        let job_id = job.id();
        job.finish(&Err::<(), _>(e));
        return Err(crate::JobError {
            error: Error::Refused(message),
            job: Some(job_id),
        });
    }
    job.finish(&Ok::<(), Error>(()));
    app.restart()
}

/// What the dialog would show for `downloaded` bytes: the whole percent, or the MiB when
/// the size isn't known. Progress goes out only when it moves.
fn download_step(downloaded: u64, total: Option<u64>) -> u64 {
    match total {
        Some(total) if total > 0 => downloaded.min(total) * 100 / total,
        _ => downloaded >> 20,
    }
}

/// The job meter for `downloaded` bytes of the installer.
fn download_progress(downloaded: u64, total: Option<u64>) -> gitgud_core::task::Progress {
    let total = total.unwrap_or(0);
    gitgud_core::task::Progress {
        phase: "Downloading the installer".to_owned(),
        percent: (downloaded.min(total) * 100)
            .checked_div(total)
            .map_or(0, |p| u8::try_from(p).unwrap_or(100)),
        done: 0,
        total: 0,
        bytes: Some(gitgud_core::task::ByteProgress {
            done: downloaded,
            total,
            per_sec: 0,
            eta_secs: None,
        }),
        cancellable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_progress_moves_by_whole_percents_or_mebibytes() {
        let total = Some(10_000);
        assert_eq!(download_step(99, total), 0);
        assert_eq!(download_step(100, total), 1);
        assert_eq!(download_step(12_000, total), 100);
        assert_eq!(download_step(5 << 20, None), 5);
        assert_eq!(download_step(5, Some(0)), 0);
    }

    #[test]
    fn install_takes_what_the_newest_check_found_not_the_last_to_answer() {
        let mut pending = Newest::new();
        let dev = pending.ask();
        let release = pending.ask();
        pending.answer(release, Some("0.9.1"));
        pending.answer(dev, Some("0.9.2-dev.4"));
        assert_eq!(pending.found, Some("0.9.1"));
        let none = pending.ask();
        pending.answer(none, None);
        assert_eq!(pending.found, None);
    }

    #[test]
    fn an_update_waits_for_the_jobs_you_started() {
        let jobs = gitgud_core::jobs::Jobs::default();
        let _own = jobs.start(JobSpec::new(JobKind::Update, "Update gitgud to 1.0.0"));
        let _fetch = jobs.start(JobSpec::new(JobKind::Fetch, "Fetch").background());
        assert!(ensure_no_work(&jobs.list()).is_ok());
        let push = jobs.start(JobSpec::new(JobKind::Push, "Push main"));
        let refused = ensure_no_work(&jobs.list()).unwrap_err().to_string();
        assert!(refused.contains("Push main"), "{refused}");
        push.finish(&Ok::<(), Error>(()));
        assert!(ensure_no_work(&jobs.list()).is_ok());
    }

    #[test]
    fn portable_without_the_uninstaller() {
        let dir = tempfile::tempdir().unwrap();
        assert!(is_portable(dir.path()));
        std::fs::write(dir.path().join("uninstall.exe"), b"").unwrap();
        assert!(!is_portable(dir.path()));
    }

    #[test]
    fn channels_ask_their_own_manifest() {
        assert_eq!(manifest_url(Channel::Release, None), RELEASE_MANIFEST);
        assert_eq!(manifest_url(Channel::Dev, None), DEV_MANIFEST);
        let local = Some("http://127.0.0.1:9/{channel}/latest.json");
        assert_eq!(
            manifest_url(Channel::Dev, local),
            "http://127.0.0.1:9/dev/latest.json"
        );
        assert_eq!(
            manifest_url(Channel::Release, local),
            "http://127.0.0.1:9/release/latest.json"
        );
    }

    #[test]
    fn a_dev_build_is_older_than_its_release_and_newer_than_the_last() {
        let v = |s: &str| Version::parse(s).unwrap();
        let dev = v("0.9.2-dev.350");
        assert!(wanted(&dev, &v("0.9.2"), Want::Newer));
        assert!(!wanted(&dev, &v("0.9.1"), Want::Newer));
        assert!(wanted(&dev, &v("0.9.1"), Want::Older));
        assert!(!wanted(&dev, &v("0.9.2"), Want::Older));
        assert!(wanted(&v("0.9.2-dev.9"), &v("0.9.2-dev.10"), Want::Newer));
        assert!(!wanted(&dev, &dev, Want::Newer));
        assert!(!wanted(&dev, &dev, Want::Older));
        assert!(wanted(&dev, &dev, Want::Any));
    }

    #[test]
    fn a_channel_says_why_it_shows_no_build() {
        assert_eq!(
            head(Ok(None)).error.as_deref(),
            Some("the channel has no build yet")
        );
        let failed = head(Err(Error::Refused("offline".to_owned())));
        assert_eq!(failed.error.as_deref(), Some("offline"));
        assert_eq!(failed.version, None);
    }

    #[test]
    fn an_update_server_out_of_reach_reads_as_unreachable() {
        let url = Url::parse("https://github.com/HappyRave/gitgud/latest.json").unwrap();
        let e = check_error(true, &"error sending request", &url);
        assert_eq!(
            e.failure(),
            gitgud_core::failure::Failure::Unreachable {
                host: Some("github.com".into())
            }
        );
        let other = check_failed(&tauri_plugin_updater::Error::ReleaseNotFound, &url);
        assert_eq!(other.failure(), gitgud_core::failure::Failure::Other);
    }

    #[test]
    fn channels_cross_ipc_in_camel_case() {
        assert_eq!(serde_json::to_string(&Channel::Dev).unwrap(), "\"dev\"");
        assert_eq!(
            serde_json::from_str::<Channel>("\"release\"").unwrap(),
            Channel::Release
        );
    }
}
