use gitgud_core::image::{PreviewTexture, Version, image_type};
use gitgud_core::model::{model_kind, model_mime};
use gitgud_core::preview::file_mime;
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::sync::lock;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use tauri::Url;
use tauri::http::{Response, StatusCode, header};

/// One `gitgud://` request.
pub(crate) struct Asked {
    pub method: String,
    pub uri: String,
    pub range: Option<String>,
    pub origin: Option<String>,
    pub body: Vec<u8>,
    pub arrived: Instant,
}

/// What answers a request, from what is on this PC unless told it may download: `None` when
/// it must.
type Answerer = Box<dyn Fn(&Asked, bool) -> Option<Response<Vec<u8>>> + Send>;

struct Task {
    asked: Asked,
    answer: Answerer,
    respond: Box<dyn FnOnce(Response<Vec<u8>>) + Send>,
}

type Lane = mpsc::SyncSender<Task>;

struct Lanes {
    fast: Lane,
    slow: Lane,
}

/// Bounded, lazily started worker pool for `gitgud://` requests, in three lanes: quick local
/// reads (`/file`, `/geometry`, `/ref`, `/audio`), heavy ones (`/image`, `/model`), and the
/// requests of either that turn out to need an LFS download, so files already here never wait
/// behind one.
#[derive(Default)]
pub(crate) struct ProtocolPool {
    lanes: OnceLock<Lanes>,
}

/// Per lane. A big scene asks for all its textures at once, and one refused isn't asked again.
const PROTOCOL_QUEUE_CAP: usize = 4096;
/// LFS downloads at once, each its own git-lfs.
const DOWNLOAD_WORKERS: usize = 4;

impl ProtocolPool {
    /// Has `asked` answered on a worker by `answer`, and the reply given to `respond`: a 503
    /// when too many wait already.
    pub(crate) fn serve(
        &self,
        asked: Asked,
        answer: impl Fn(&Asked, bool) -> Option<Response<Vec<u8>>> + Send + 'static,
        respond: impl FnOnce(Response<Vec<u8>>) + Send + 'static,
    ) {
        let lanes = self.lanes.get_or_init(|| {
            let total =
                std::thread::available_parallelism().map_or(8, |n| (n.get() * 2).clamp(8, 16));
            let fast_workers = (total / 2).max(4);
            let slow_workers = (total - fast_workers).max(4);
            let downloads = start_workers("download", DOWNLOAD_WORKERS, None);
            Lanes {
                fast: start_workers("fast", fast_workers, Some(&downloads)),
                slow: start_workers("slow", slow_workers, Some(&downloads)),
            }
        });
        let lane = if is_slow_route(&asked.uri) {
            &lanes.slow
        } else {
            &lanes.fast
        };
        Task {
            asked,
            answer: Box::new(answer),
            respond: Box::new(respond),
        }
        .queue(lane);
    }
}

impl Task {
    fn queue(self, lane: &Lane) {
        let refused = match lane.try_send(self) {
            Ok(()) => return,
            Err(mpsc::TrySendError::Full(task)) => task,
            Err(mpsc::TrySendError::Disconnected(task)) => {
                eprintln!("gitgud: no thread left to answer a file request");
                task
            }
        };
        (refused.respond)(service_unavailable(refused.asked.origin.as_deref()));
    }

    /// Answers here, or in the lane for `downloads` when that takes one.
    fn run(self, downloads: Option<&Lane>) {
        match ((self.answer)(&self.asked, downloads.is_none()), downloads) {
            (Some(reply), _) => (self.respond)(reply),
            (None, Some(downloads)) => self.queue(downloads),
            (None, None) => (self.respond)(service_unavailable(self.asked.origin.as_deref())),
        }
    }
}

fn is_slow_route(uri: &str) -> bool {
    let path = Url::parse(uri).ok().map(|u| u.path().to_owned());
    matches!(path.as_deref(), Some("/image" | "/model"))
}

fn service_unavailable(origin: Option<&str>) -> Response<Vec<u8>> {
    let mut reply = Response::builder();
    if let Some(ao) = allowed_origin(origin) {
        reply = reply.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, ao);
    }
    reply
        .status(StatusCode::SERVICE_UNAVAILABLE)
        .header(header::VARY, "Origin")
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::RETRY_AFTER, "1")
        .body(b"too many concurrent preview requests".to_vec())
        .expect("503 response")
}

fn start_workers(lane: &'static str, workers: usize, downloads: Option<&Lane>) -> Lane {
    let (tx, rx) = mpsc::sync_channel::<Task>(PROTOCOL_QUEUE_CAP);
    let rx = Arc::new(Mutex::new(rx));
    for i in 0..workers {
        let (rx, downloads) = (rx.clone(), downloads.cloned());
        let started = std::thread::Builder::new()
            .name(format!("gitgud-protocol-{lane}-{i}"))
            .spawn(move || {
                loop {
                    let next = lock(&rx).recv();
                    let Ok(task) = next else { break };
                    task.run(downloads.as_ref());
                }
            });
        if let Err(e) = started {
            eprintln!("gitgud: cannot start {lane} file request thread {i}: {e}");
        }
    }
    tx
}

const MAX_UPLOAD_BYTES: usize = 128 * 1024 * 1024;
/// The most a range answer holds: a player asks `bytes=0-` first and goes on from there.
const RANGE_CHUNK: u64 = 4 * 1024 * 1024;

/// Answers `gitgud://localhost/image?repo=1&path=a.png&at=index` (on Windows
/// `http://gitgud.localhost/image?...`) with the image bytes, so the webview can
/// show a version of an image without base64 over IPC. `at` is `head`,
/// `index`, `worktree`, `yours`, `theirs`, or `commit` / `parent` with `commit=<id>`.
/// `/model` serves a 3D model the same way (with `mesh=<fileID>`, a Mesh stored inside
/// a scene or prefab, as GLB; with `terrain=1`, a TerrainData asset as GLB, its painted
/// layers baked into a `max` px texture); `/ref?path=<model>&ref=<name>`
/// serves the file that model refers to as `ref` (a texture, a glTF buffer);
/// `/file` serves any file as stored (audio, video, PDF, fonts, data), and answers a
/// `range` (`bytes=a-b` or `bytes=a-`) with 206 and at most [`RANGE_CHUNK`] bytes, so a
/// video streams from disk; `/audio` a sound file decoded to WAV, for formats the
/// webview can't play (AIFF).
/// `/geometry?repo=1&key=<key>` answers a model file's meshes as the viewer packed
/// them (404 when none were kept); a POST with the packed bytes as body keeps them.
///
/// The `Server-Timing` header gives `queue` (waiting for a thread), `read` (the file's bytes
/// as stored), `shrink` (texture work, reading an LFS object, waiting for a decode slot and
/// decoding included when the texture wasn't kept) and `total`.
///
/// `None` when it takes an LFS download and `download` doesn't allow one.
pub(crate) fn answer(
    session: &Session,
    asked: &Asked,
    download: bool,
) -> Option<Response<Vec<u8>>> {
    let cors_origin = allowed_origin(asked.origin.as_deref());
    if asked.method == "OPTIONS" {
        return Some(preflight(cors_origin));
    }
    let started = Instant::now();
    let mut steps = Steps {
        queue: started - asked.arrived,
        ..Default::default()
    };
    let answer = guarded(|| read(session, asked, download, &mut steps));
    if !download
        && matches!(&answer, Err(e) if e.kind == Some(NOT_DOWNLOADED))
        && Url::parse(&asked.uri).is_ok_and(|url| may_fetch(&url))
    {
        return None;
    }
    let timing = format!(
        "queue;dur={:.1}, read;dur={:.1}, shrink;dur={:.1}, total;dur={:.1}",
        ms(steps.queue),
        ms(steps.read),
        ms(steps.shrink),
        ms(started.elapsed()),
    );
    Some(response(answer, cors_origin, timing))
}

fn allowed_origin(origin: Option<&str>) -> Option<&'static str> {
    match origin? {
        "http://tauri.localhost" => Some("http://tauri.localhost"),
        "https://tauri.localhost" => Some("https://tauri.localhost"),
        "tauri://localhost" => Some("tauri://localhost"),
        #[cfg(debug_assertions)]
        "http://localhost:1420" => Some("http://localhost:1420"),
        #[cfg(debug_assertions)]
        "http://127.0.0.1:1420" => Some("http://127.0.0.1:1420"),
        _ => None,
    }
}

fn preflight(cors_origin: Option<&'static str>) -> Response<Vec<u8>> {
    let Some(ao) = cors_origin else {
        return Response::builder()
            .status(StatusCode::FORBIDDEN)
            .header(header::VARY, "Origin")
            .body(Vec::new())
            .expect("static headers are valid");
    };
    Response::builder()
        .status(StatusCode::NO_CONTENT)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, ao)
        .header(header::VARY, "Origin")
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, OPTIONS")
        .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Content-Type, Range")
        .header(header::ACCESS_CONTROL_MAX_AGE, "86400")
        .body(Vec::new())
        .expect("static headers are valid")
}

fn response(
    answer: Answer,
    cors_origin: Option<&'static str>,
    timing: String,
) -> Response<Vec<u8>> {
    match answer {
        Ok(Reply {
            bytes,
            mime,
            ranges,
            part,
            immutable,
        }) => {
            let mut reply = Response::builder();
            if ranges {
                reply = reply.header(header::ACCEPT_RANGES, "bytes");
            }
            if let Some((start, total)) = part {
                if bytes.is_empty() {
                    reply = reply
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(header::CONTENT_RANGE, format!("bytes */{total}"));
                } else {
                    let last = start + bytes.len() as u64 - 1;
                    let total = total.max(last + 1);
                    reply = reply.status(StatusCode::PARTIAL_CONTENT).header(
                        header::CONTENT_RANGE,
                        format!("bytes {start}-{last}/{total}"),
                    );
                }
            }
            let cache_control = if immutable {
                "public, max-age=31536000, immutable"
            } else {
                "no-store"
            };
            reply = reply
                .header(header::CONTENT_TYPE, mime)
                .header(header::CONTENT_LENGTH, bytes.len())
                .header(header::CACHE_CONTROL, cache_control)
                // Repo files are data: never sniffed, and an SVG or HTML one can't run script.
                .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
                .header(header::CONTENT_SECURITY_POLICY, "sandbox")
                .header(header::VARY, "Origin")
                .header(
                    header::ACCESS_CONTROL_EXPOSE_HEADERS,
                    "Content-Length, Content-Range, Server-Timing, X-Gitgud-Error",
                )
                .header("Server-Timing", timing);
            if let Some(ao) = cors_origin {
                reply = reply.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, ao);
            }
            reply.body(bytes)
        }
        Err(err) => {
            let mut reply = Response::builder()
                .status(err.status)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::VARY, "Origin")
                .header(
                    header::ACCESS_CONTROL_EXPOSE_HEADERS,
                    "Content-Range, X-Gitgud-Error",
                );
            if let Some(ao) = cors_origin {
                reply = reply.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, ao);
            }
            if let Some(kind) = err.kind {
                reply = reply.header("X-Gitgud-Error", kind);
            }
            if let Some(cr) = err.content_range {
                reply = reply.header(header::CONTENT_RANGE, cr);
            }
            reply.body(err.message.into_bytes())
        }
    }
    .expect("static headers are valid")
}

struct ErrReply {
    status: StatusCode,
    kind: Option<&'static str>,
    message: String,
    content_range: Option<String>,
}

impl ErrReply {
    fn plain(status: StatusCode, message: String) -> Self {
        Self {
            status,
            kind: None,
            message,
            content_range: None,
        }
    }
}

#[derive(Debug)]
struct Reply {
    bytes: Vec<u8>,
    mime: &'static str,
    /// Whether a range of it can be asked for.
    ranges: bool,
    /// First byte and file length, when `bytes` is only a range.
    part: Option<(u64, u64)>,
    /// Whether it stays the same forever, so the webview may keep it.
    immutable: bool,
}

impl Reply {
    fn whole(bytes: Vec<u8>, mime: &'static str) -> Self {
        Self {
            bytes,
            mime,
            ranges: false,
            part: None,
            immutable: false,
        }
    }
}

type Answer = Result<Reply, ErrReply>;

/// `read`, answering 500 when it panics: a decoder that panics on a malformed
/// file must still answer, or the viewer waits forever.
fn guarded(read: impl FnOnce() -> Answer) -> Answer {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or_else(|panic| {
        let reason = panic
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_owned());
        Err(ErrReply::plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("gitgud failed reading this file: {reason}"),
        ))
    })
}

#[cfg(test)]
fn respond_timed(
    session: &Session,
    method: &str,
    uri: &str,
    range: Option<&str>,
    origin: Option<&str>,
    body: &[u8],
    arrived: Instant,
) -> Response<Vec<u8>> {
    let asked = Asked {
        method: method.to_owned(),
        uri: uri.to_owned(),
        range: range.map(str::to_owned),
        origin: origin.map(str::to_owned),
        body: body.to_vec(),
        arrived,
    };
    answer(session, &asked, true).expect("downloads are allowed")
}

#[cfg(test)]
pub fn respond(session: &Session, uri: &str) -> Response<Vec<u8>> {
    respond_timed(
        session,
        "GET",
        uri,
        None,
        Some("http://tauri.localhost"),
        &[],
        Instant::now(),
    )
}

/// Where a `Range: bytes=a-b` or `bytes=a-` header starts and, if it says, ends
/// (inclusive, maybe before the start). `None` for a form answered whole: several
/// ranges, or a suffix.
fn byte_range(header: &str) -> Option<(u64, Option<u64>)> {
    let (a, b) = header.strip_prefix("bytes=")?.split_once('-')?;
    let start = a.trim().parse().ok()?;
    let end = match b.trim() {
        "" => None,
        b => Some(b.parse().ok()?),
    };
    Some((start, end))
}

#[derive(Default)]
struct Steps {
    queue: Duration,
    read: Duration,
    shrink: Duration,
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Runs `f`, adding its time to `into`.
fn timed<T>(into: &mut Duration, f: impl FnOnce() -> Result<T, Error>) -> Result<T, ErrReply> {
    let t = Instant::now();
    let out = f();
    *into += t.elapsed();
    out.map_err(fail)
}

fn bad(message: &str) -> ErrReply {
    ErrReply::plain(StatusCode::BAD_REQUEST, message.to_owned())
}

/// `X-Gitgud-Error` for an LFS object that isn't here.
const NOT_DOWNLOADED: &str = "notDownloaded";

/// `fetch=0`: nothing is downloaded (the LFS dialog's clay pictures).
fn may_fetch(url: &Url) -> bool {
    !url.query_pairs().any(|(k, v)| k == "fetch" && v == "0")
}

/// The answer to one request, downloading only when `download` allows.
fn read(session: &Session, asked: &Asked, download: bool, steps: &mut Steps) -> Answer {
    let (method, range) = (asked.method.as_str(), asked.range.as_deref());
    let url = Url::parse(&asked.uri).map_err(|e| bad(&e.to_string()))?;
    let param = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    let repo: u32 = param("repo")
        .and_then(|r| r.parse().ok())
        .ok_or_else(|| bad("missing repo"))?;
    if url.path() == "/geometry" {
        let key = param("key").ok_or_else(|| bad("missing key"))?;
        return if method == "POST" {
            keep_geometry(session, repo, &key, &asked.body)
        } else {
            kept_geometry(session, repo, &key, steps)
        };
    }
    if method != "GET" {
        return Err(ErrReply::plain(
            StatusCode::METHOD_NOT_ALLOWED,
            format!("{method} {}", url.path()),
        ));
    }
    let path = param("path").ok_or_else(|| bad("missing path"))?;
    let commit = || param("commit").ok_or_else(|| bad("missing commit"));
    let version = match param("at").as_deref() {
        Some("head") => Version::Head,
        Some("index") => Version::Index,
        Some("worktree") => Version::Worktree,
        Some("yours") => Version::Yours,
        Some("theirs") => Version::Theirs,
        Some("draft") => Version::Draft,
        Some("commit") => Version::Commit(commit()?),
        Some("parent") => Version::Parent(commit()?),
        _ => return Err(bad("unknown version")),
    };
    let max = param("max").and_then(|m| m.parse::<u32>().ok());
    let shrink = max.map(|max| Shrink {
        max,
        bc: param("gpu").as_deref() == Some("bc"),
    });
    let fetch = download && may_fetch(&url);
    let reply = match url.path() {
        "/file" => serve_file(session, repo, &path, &version, range, fetch, steps)?,
        "/model" => {
            let (bytes, mime) = if let Some(ids) = param("meshes") {
                let ids: Vec<&str> = ids.split(',').filter(|s| !s.is_empty()).collect();
                let bytes = timed(&mut steps.read, || {
                    session.inline_meshes(repo, &path, &version, &ids, fetch)
                })?;
                (bytes, "application/octet-stream")
            } else if param("terrain").is_some() {
                let bytes = timed(&mut steps.read, || {
                    session.terrain_glb(repo, &path, &version, max.unwrap_or(0), fetch)
                })?;
                (bytes, "model/gltf-binary")
            } else if let Some(mesh) = param("mesh") {
                let bytes = timed(&mut steps.read, || {
                    session.inline_mesh(repo, &path, &version, &mesh, fetch)
                })?;
                (bytes, "model/gltf-binary")
            } else {
                let kind = model_kind(&path).ok_or_else(|| bad("not a 3D model"))?;
                let bytes = timed(&mut steps.read, || {
                    session.model_bytes(repo, &path, &version, fetch)
                })?;
                (bytes, model_mime(kind))
            };
            Reply::whole(bytes, mime)
        }
        "/audio" => {
            let bytes = timed(&mut steps.read, || {
                session.audio_wav(repo, &path, &version, fetch)
            })?;
            Reply::whole(bytes, "audio/wav")
        }
        "/ref" => {
            let reference = param("ref").ok_or_else(|| bad("missing ref"))?;
            let path = timed(&mut steps.read, || {
                session.resolve_model_ref(repo, &path, &reference, &version)
            })?;
            if image_type(&path).is_some() {
                serve_image(session, repo, &path, &version, shrink, fetch, steps)?
            } else {
                let bytes = timed(&mut steps.read, || {
                    session.file_bytes(repo, &path, &version, fetch)
                })?;
                Reply::whole(bytes, "application/octet-stream")
            }
        }
        "/image" => serve_image(session, repo, &path, &version, shrink, fetch, steps)?,
        other => {
            return Err(ErrReply::plain(
                StatusCode::NOT_FOUND,
                format!("unknown route {other}"),
            ));
        }
    };
    Ok(Reply {
        immutable: may_fetch(&url) && matches!(version, Version::Commit(_) | Version::Parent(_)),
        ..reply
    })
}

fn keep_geometry(session: &Session, repo: u32, key: &str, packed: &[u8]) -> Answer {
    if packed.len() > MAX_UPLOAD_BYTES {
        return Err(ErrReply::plain(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "upload exceeds {} MiB limit",
                MAX_UPLOAD_BYTES / (1024 * 1024)
            ),
        ));
    }
    session.keep_geometry(repo, key, packed).map_err(fail)?;
    Ok(Reply::whole(Vec::new(), "text/plain"))
}

fn kept_geometry(session: &Session, repo: u32, key: &str, steps: &mut Steps) -> Answer {
    let bytes = timed(&mut steps.read, || session.kept_geometry(repo, key))?.ok_or_else(|| {
        ErrReply::plain(StatusCode::NOT_FOUND, format!("no meshes kept for {key}"))
    })?;
    Ok(Reply {
        immutable: true,
        ..Reply::whole(bytes, "application/octet-stream")
    })
}

fn serve_file(
    session: &Session,
    repo: u32,
    path: &str,
    version: &Version,
    range: Option<&str>,
    fetch: bool,
    steps: &mut Steps,
) -> Answer {
    let (bytes, part) = if let Some((start, end)) = range.and_then(byte_range) {
        let asked = match end {
            None => RANGE_CHUNK,
            Some(end) => end
                .checked_sub(start)
                .map(|n| n.saturating_add(1))
                .ok_or_else(|| {
                    ErrReply::plain(
                        StatusCode::RANGE_NOT_SATISFIABLE,
                        "invalid byte range".to_owned(),
                    )
                })?,
        };
        let got = timed(&mut steps.read, || {
            session.file_range(repo, path, version, start, asked.min(RANGE_CHUNK), fetch)
        })?;
        if start >= got.total || got.bytes.is_empty() {
            let actual = if got.bytes.is_empty() && start < got.total {
                start
            } else {
                got.total
            };
            return Err(ErrReply {
                content_range: Some(format!("bytes */{actual}")),
                ..ErrReply::plain(
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    format!("{path} is {actual} bytes"),
                )
            });
        }
        let total = got.total.max(got.start + got.bytes.len() as u64);
        (got.bytes, Some((got.start, total)))
    } else {
        let bytes = timed(&mut steps.read, || {
            session.file_bytes(repo, path, version, fetch)
        })?;
        (bytes, None)
    };
    Ok(Reply {
        ranges: true,
        part,
        ..Reply::whole(bytes, file_mime(path))
    })
}

/// How far an image is shrunk for a texture: `max` px a side, block compressed when `bc`.
#[derive(Clone, Copy)]
struct Shrink {
    max: u32,
    bc: bool,
}

fn serve_image(
    session: &Session,
    repo: u32,
    path: &str,
    version: &Version,
    shrink: Option<Shrink>,
    fetch: bool,
    steps: &mut Steps,
) -> Answer {
    let mime = image_type(path).ok_or_else(|| bad("not an image"))?;
    let Some(Shrink { max, bc }) = shrink else {
        let bytes = timed(&mut steps.read, || {
            session.image_bytes(repo, path, version, fetch)
        })?;
        return Ok(Reply::whole(bytes, mime));
    };
    // Kept textures are found by the file as stored, so a hit decodes nothing.
    let stored = timed(&mut steps.read, || {
        session.stored_image(repo, path, version)
    })?;
    let texture = timed(&mut steps.shrink, || {
        session.preview_texture(repo, path, stored, max, bc, fetch)
    })?;
    Ok(match texture {
        PreviewTexture::Dds(dds) => Reply::whole(dds, "image/vnd-ms.dds"),
        PreviewTexture::Png(png) => Reply::whole(png, "image/png"),
        PreviewTexture::Original(bytes) => Reply::whole(bytes, mime),
    })
}

fn fail(e: Error) -> ErrReply {
    let (status, kind) = match e {
        // Tells the viewers to offer "Fetch".
        Error::NotDownloaded(_) => (StatusCode::FAILED_DEPENDENCY, Some(NOT_DOWNLOADED)),
        Error::NotInVersion(_) => (StatusCode::NOT_FOUND, Some("notInVersion")),
        Error::Refused(_) | Error::UnknownRepo(_) => (StatusCode::NOT_FOUND, None),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, None),
    };
    ErrReply {
        status,
        kind,
        message: e.to_string(),
        content_range: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitgud_core::testing::TestRepo;

    fn asked(route: &str) -> Asked {
        Asked {
            method: "GET".to_owned(),
            uri: format!("http://gitgud.localhost{route}"),
            range: None,
            origin: Some("http://tauri.localhost".to_owned()),
            body: Vec::new(),
            arrived: Instant::now(),
        }
    }

    fn body(r: &Response<Vec<u8>>) -> String {
        String::from_utf8_lossy(r.body()).into_owned()
    }

    #[test]
    fn a_reader_that_panics_still_answers() {
        let answer = guarded(|| panic!("bad TGA header"));
        let err = answer.unwrap_err();
        assert_eq!(err.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(err.message.contains("bad TGA header"), "{}", err.message);
    }

    #[test]
    fn serves_an_image_version_with_its_type() {
        let repo = TestRepo::init();
        std::fs::write(repo.path().join("t.png"), b"\x89PNG\0one").unwrap();
        repo.commit_all("one");
        std::fs::write(repo.path().join("t.png"), b"\x89PNG\0two").unwrap();
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();

        let r = respond(
            &session,
            &format!("http://gitgud.localhost/image?repo={id}&path=t.png&at=commit&commit={head}"),
        );
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(
            r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            "http://tauri.localhost"
        );
        assert_eq!(r.body(), b"\x89PNG\0one");
        let timing = r.headers()["Server-Timing"].to_str().unwrap();
        assert!(
            timing.starts_with("queue;dur=")
                && timing.contains(", read;dur=")
                && timing.contains(", total;dur="),
            "{timing}"
        );

        let r = respond(
            &session,
            &format!("gitgud://localhost/image?repo={id}&path=t.png&at=worktree"),
        );
        assert_eq!(r.body(), b"\x89PNG\0two");

        assert_eq!(image_type("albedo.dds"), Some("image/png"));
        assert_eq!(image_type("light.exr"), Some("image/png"));
        assert_eq!(image_type("sky.hdr"), Some("image/png"));
        assert_eq!(image_type("mask.tiff"), Some("image/png"));
    }

    #[test]
    fn a_model_asked_with_fetch_0_is_refused_when_its_lfs_object_isnt_here() {
        let repo = TestRepo::init();
        repo.write(
            "Art/crate.fbx",
            &format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 10\n",
                "a".repeat(64)
            ),
        )
        .commit_all("one");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;

        let r = respond(
            &session,
            &format!(
                "http://gitgud.localhost/model?repo={id}&path=Art%2Fcrate.fbx&at=head&fetch=0"
            ),
        );
        assert_eq!(r.status(), StatusCode::FAILED_DEPENDENCY);
        assert!(String::from_utf8_lossy(r.body()).contains("isn't downloaded"));
    }

    #[test]
    fn serves_models_and_the_textures_they_refer_to() {
        let repo = TestRepo::init();
        repo.write("Art/boat.gltf", "{\"asset\":{}}")
            .write("Art/Textures/hull.png", "\u{89}PNG-hull")
            .write("Art/boat.bin", "buffer")
            .commit_all("one");
        repo.write("Art/boat.gltf", "{\"asset\":{\"v\":2}}");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;

        let r = respond(
            &session,
            &format!("http://gitgud.localhost/model?repo={id}&path=Art%2Fboat.gltf&at=head"),
        );
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "model/gltf+json");
        assert_eq!(r.headers()[header::CONTENT_LENGTH], "12");
        assert_eq!(r.body(), b"{\"asset\":{}}");
        let r = respond(
            &session,
            &format!("http://gitgud.localhost/model?repo={id}&path=Art%2Fboat.gltf&at=worktree"),
        );
        assert_eq!(r.body(), b"{\"asset\":{\"v\":2}}");
        let r = respond(
            &session,
            &format!(
                "http://gitgud.localhost/model?repo={id}&path=Art%2Fboat.gltf&at=head&fetch=0"
            ),
        );
        assert_eq!(r.body(), b"{\"asset\":{}}");

        let r = respond(
            &session,
            &format!(
                "http://gitgud.localhost/ref?repo={id}&path=Art%2Fboat.gltf&ref=C%3A%5Cart%5Chull.png&at=head"
            ),
        );
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(r.body(), "\u{89}PNG-hull".as_bytes());

        let pdf = respond(
            &session,
            &format!("http://gitgud.localhost/file?repo={id}&path=Art%2Fboat.bin&at=head"),
        );
        assert_eq!(pdf.status(), StatusCode::OK);
        assert_eq!(pdf.body(), b"buffer");
        assert_eq!(
            pdf.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );

        let bin = respond(
            &session,
            &format!(
                "http://gitgud.localhost/ref?repo={id}&path=Art%2Fboat.gltf&ref=boat.bin&at=head"
            ),
        );
        assert_eq!(bin.status(), StatusCode::OK);
        assert_eq!(
            bin.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );
        assert_eq!(bin.body(), b"buffer");
        let missing = respond(
            &session,
            &format!(
                "http://gitgud.localhost/ref?repo={id}&path=Art%2Fboat.gltf&ref=deck.png&at=head"
            ),
        );
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert!(body(&missing).contains("deck.png"));
        let not_model = respond(
            &session,
            &format!(
                "http://gitgud.localhost/model?repo={id}&path=Art%2FTextures%2Fhull.png&at=head"
            ),
        );
        assert_eq!(not_model.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn serves_several_inline_meshes_in_one_answer() {
        let repo = TestRepo::init();
        repo.write(
            "Assets/Room.unity",
            "%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Name: A\n",
        )
        .commit_all("one");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let r = respond(
            &session,
            &format!(
                "http://gitgud.localhost/model?repo={id}&path=Assets%2FRoom.unity&at=head&meshes=7,-8"
            ),
        );
        assert_eq!(r.status(), StatusCode::OK);
        let b = r.body();
        let mut at = 0;
        let mut entries = Vec::new();
        while at < b.len() {
            let ok = b[at];
            at += 1;
            let mut field = || {
                let len = u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
                at += 4 + len;
                String::from_utf8_lossy(&b[at - len..at]).into_owned()
            };
            let mesh = field();
            entries.push((ok, mesh, field()));
        }
        assert_eq!(
            entries,
            [
                (
                    0,
                    "7".to_owned(),
                    "Assets/Room.unity has no Mesh &7".to_owned()
                ),
                (
                    0,
                    "-8".to_owned(),
                    "Assets/Room.unity has no Mesh &-8".to_owned()
                ),
            ]
        );
        let gone = respond(
            &session,
            &format!(
                "http://gitgud.localhost/model?repo={id}&path=Assets%2FGone.unity&at=head&meshes=7"
            ),
        );
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn decodes_paths_and_reports_what_is_wrong() {
        let repo = TestRepo::init();
        std::fs::create_dir_all(repo.path().join("a b")).unwrap();
        std::fs::write(repo.path().join("a b/t&1.png"), b"\x89PNG\0x").unwrap();
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;

        let ok = respond(
            &session,
            &format!("http://gitgud.localhost/image?repo={id}&path=a%20b%2Ft%261.png&at=worktree"),
        );
        assert_eq!(ok.body(), b"\x89PNG\0x");

        let cases = [
            (
                format!("repo={id}&path=t.png&at=head"),
                StatusCode::NOT_FOUND,
            ),
            (
                format!("repo={id}&path=a.txt&at=head"),
                StatusCode::BAD_REQUEST,
            ),
            (
                format!("repo={id}&path=t.png&at=later"),
                StatusCode::BAD_REQUEST,
            ),
            (
                format!("repo={id}&path=t.png&at=commit"),
                StatusCode::BAD_REQUEST,
            ),
            (
                "repo=99&path=t.png&at=head".to_owned(),
                StatusCode::NOT_FOUND,
            ),
            ("path=t.png&at=head".to_owned(), StatusCode::BAD_REQUEST),
        ];
        for (query, status) in cases {
            let r = respond(&session, &format!("http://gitgud.localhost/image?{query}"));
            assert_eq!(r.status(), status, "{query}: {}", body(&r));
            assert_eq!(
                r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
                "http://tauri.localhost"
            );
        }
    }

    #[test]
    fn shrinks_textures_on_request() {
        let repo = TestRepo::init();
        let img = image::RgbaImage::new(3000, 1500);
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        std::fs::write(repo.path().join("big.png"), png.get_ref()).unwrap();
        repo.commit_all("one");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let get = |q: &str| {
            respond(
                &session,
                &format!("http://gitgud.localhost/image?repo={id}&path=big.png&at=head{q}"),
            )
        };
        let full = get("");
        assert_eq!(full.body(), png.get_ref());
        let small = get("&max=1024");
        assert_eq!(small.headers()[header::CONTENT_TYPE], "image/png");
        let back = image::load_from_memory(small.body()).unwrap();
        assert_eq!((back.width(), back.height()), (1024, 512));

        let bc = get("&max=1024&gpu=bc");
        assert_eq!(bc.headers()[header::CONTENT_TYPE], "image/vnd-ms.dds");
        assert_eq!(&bc.body()[0..4], b"DDS ");
        let ignored = get("&gpu=bc");
        assert_eq!(
            ignored.body(),
            png.get_ref(),
            "only 3D previews (max) are compressed"
        );
    }

    #[test]
    fn keeps_and_serves_packed_meshes_by_key() {
        let repo = TestRepo::init();
        repo.write("a.txt", "x").commit_all("one");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let url = format!("http://gitgud.localhost/geometry?repo={id}&key=fbx%7Cblob1%7C1");
        let at = Instant::now();

        let missing = respond_timed(
            &session,
            "GET",
            &url,
            None,
            Some("http://tauri.localhost"),
            &[],
            at,
        );
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let kept = respond_timed(
            &session,
            "POST",
            &url,
            None,
            Some("http://tauri.localhost"),
            b"packed",
            at,
        );
        assert_eq!(kept.status(), StatusCode::OK);
        let hit = respond_timed(
            &session,
            "GET",
            &url,
            None,
            Some("http://tauri.localhost"),
            &[],
            at,
        );
        assert_eq!(hit.status(), StatusCode::OK);
        assert_eq!(hit.body(), b"packed");
        assert_eq!(
            hit.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );

        let other = format!("http://gitgud.localhost/image?repo={id}&path=a.png&at=head");
        let refused = respond_timed(
            &session,
            "POST",
            &other,
            None,
            Some("http://tauri.localhost"),
            b"x",
            at,
        );
        assert_eq!(refused.status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    #[test]
    fn a_range_of_a_file_comes_as_a_part_from_disk_or_from_git() {
        let repo = TestRepo::init();
        repo.write("clip.mp4", "0123456789").commit_all("one");
        repo.write("clip.mp4", "abcdefghijklmnop");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let get = |at: &str, range: &str| {
            let url = format!("http://gitgud.localhost/file?repo={id}&path=clip.mp4&at={at}");
            respond_timed(
                &session,
                "GET",
                &url,
                Some(range),
                Some("http://tauri.localhost"),
                &[],
                Instant::now(),
            )
        };

        let disk = get("worktree", "bytes=2-5");
        assert_eq!(disk.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(disk.body(), b"cdef");
        assert_eq!(disk.headers()[header::CONTENT_RANGE], "bytes 2-5/16");
        assert_eq!(disk.headers()[header::ACCEPT_RANGES], "bytes");

        let open = get("worktree", "bytes=10-");
        assert_eq!(open.body(), b"klmnop", "to the end, within a chunk");
        assert_eq!(open.headers()[header::CONTENT_RANGE], "bytes 10-15/16");

        let blob = get("head", "bytes=7-20");
        assert_eq!(blob.body(), b"789", "a version in git, cut at its end");
        assert_eq!(blob.headers()[header::CONTENT_RANGE], "bytes 7-9/10");

        assert_eq!(
            get("head", "bytes=10-").status(),
            StatusCode::RANGE_NOT_SATISFIABLE
        );
        let whole = get("head", "bytes=-3");
        assert_eq!(
            (whole.status(), whole.body().as_slice()),
            (StatusCode::OK, b"0123456789".as_slice()),
            "a suffix range is answered whole"
        );
    }

    #[test]
    fn reads_byte_range_headers() {
        assert_eq!(byte_range("bytes=0-"), Some((0, None)));
        assert_eq!(byte_range("bytes=5-9"), Some((5, Some(9))));
        assert_eq!(byte_range("bytes=9-5"), Some((9, Some(5))));
        assert_eq!(byte_range("bytes=-500"), None);
        assert_eq!(byte_range("bytes=0-1,4-5"), None);
        assert_eq!(byte_range("items=0-1"), None);
    }

    #[test]
    fn serves_a_sound_decoded_to_wav() {
        let repo = TestRepo::init();
        let wav = gitgud_core::audio::sine_wav(22_050, 1, 0.5, 0.5);
        std::fs::write(repo.path().join("horn.wav"), &wav).unwrap();
        repo.write("notes.wav", "not audio").commit_all("one");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let r = respond(
            &session,
            &format!("http://gitgud.localhost/audio?repo={id}&path=horn.wav&at=head"),
        );
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "audio/wav");
        assert_eq!(r.body(), &wav);
        let bad = respond(
            &session,
            &format!("http://gitgud.localhost/audio?repo={id}&path=notes.wav&at=head"),
        );
        assert_eq!(bad.status(), StatusCode::NOT_FOUND);
        assert!(body(&bad).contains("not a sound file"));
    }

    #[test]
    fn options_preflight_answers_with_cors_headers() {
        let session = Session::default();
        let r = respond_timed(
            &session,
            "OPTIONS",
            "http://gitgud.localhost/geometry?repo=1&key=k",
            None,
            Some("http://tauri.localhost"),
            &[],
            Instant::now(),
        );
        assert_eq!(r.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            "http://tauri.localhost"
        );
        assert_eq!(r.headers()[header::VARY], "Origin");
        let denied = respond_timed(
            &session,
            "OPTIONS",
            "http://gitgud.localhost/geometry?repo=1&key=k",
            None,
            Some("https://evil.example"),
            &[],
            Instant::now(),
        );
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        assert!(
            !denied
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        );
        let denied_get = respond_timed(
            &session,
            "GET",
            "http://gitgud.localhost/geometry?repo=1&key=k",
            None,
            Some("https://evil.example"),
            &[],
            Instant::now(),
        );
        assert!(
            !denied_get
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        );
        assert!(
            r.headers()[header::ACCESS_CONTROL_ALLOW_METHODS]
                .to_str()
                .unwrap()
                .contains("POST")
        );
    }

    #[test]
    fn model_ref_with_max_and_bc_serves_shrunk_and_compressed_from_cache() {
        let repo = TestRepo::init();
        let img = image::RgbaImage::new(2048, 1024);
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        repo.write("Art/boat.gltf", "{\"asset\":{}}");
        std::fs::create_dir_all(repo.path().join("Art")).unwrap();
        std::fs::write(repo.path().join("Art/hull.png"), png.get_ref()).unwrap();
        repo.commit_all("one");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let r = respond(
            &session,
            &format!(
                "http://gitgud.localhost/ref?repo={id}&path=Art%2Fboat.gltf&ref=hull.png&at=head&max=512&gpu=bc"
            ),
        );
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/vnd-ms.dds");
        assert_eq!(&r.body()[0..4], b"DDS ");
        let side = |at: usize| u32::from_le_bytes(r.body()[at..at + 4].try_into().unwrap());
        assert_eq!((side(16), side(12)), (512, 256), "width and height");
    }

    #[test]
    fn routes_headers_ranges_and_errors_are_well_formed() {
        let repo = TestRepo::init();
        repo.write("pic.png", "\u{89}PNG\0v1")
            .write("empty.bin", "")
            .commit_all("one");
        let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;

        // Unknown route returns 404, not 400 "not an image".
        let unknown = respond(
            &session,
            &format!("http://gitgud.localhost/unknown?repo={id}&path=pic.png&at=head"),
        );
        assert_eq!(unknown.status(), StatusCode::NOT_FOUND);

        // Immutable commit versions cache aggressively; mutable versions stay no-store.
        let immutable = respond(
            &session,
            &format!(
                "http://gitgud.localhost/image?repo={id}&path=pic.png&at=commit&commit={head}"
            ),
        );
        assert_eq!(
            immutable.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        let mutable = respond(
            &session,
            &format!("http://gitgud.localhost/image?repo={id}&path=pic.png&at=worktree"),
        );
        assert_eq!(mutable.headers()[header::CACHE_CONTROL], "no-store");

        // Missing file carries X-Gitgud-Error: notInVersion.
        let missing = respond(
            &session,
            &format!("http://gitgud.localhost/image?repo={id}&path=gone.png&at=head"),
        );
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(missing.headers()["X-Gitgud-Error"], "notInVersion");

        // 200 OK /file advertises Accept-Ranges; reversed/empty/u64::MAX ranges behave cleanly.
        let full_file = respond(
            &session,
            &format!("http://gitgud.localhost/file?repo={id}&path=pic.png&at=head"),
        );
        assert_eq!(full_file.status(), StatusCode::OK);
        assert_eq!(full_file.headers()[header::ACCEPT_RANGES], "bytes");

        let rev = respond_timed(
            &session,
            "GET",
            &format!("http://gitgud.localhost/file?repo={id}&path=pic.png&at=head"),
            Some("bytes=9-5"),
            Some("http://tauri.localhost"),
            &[],
            Instant::now(),
        );
        assert_eq!(rev.status(), StatusCode::RANGE_NOT_SATISFIABLE);

        let empty_probe = respond_timed(
            &session,
            "GET",
            &format!("http://gitgud.localhost/file?repo={id}&path=empty.bin&at=head"),
            Some("bytes=0-0"),
            Some("http://tauri.localhost"),
            &[],
            Instant::now(),
        );
        assert_eq!(empty_probe.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(empty_probe.headers()[header::CONTENT_RANGE], "bytes */0");

        let max_end = respond_timed(
            &session,
            "GET",
            &format!("http://gitgud.localhost/file?repo={id}&path=pic.png&at=head"),
            Some(&format!("bytes=0-{}", u64::MAX)),
            Some("http://tauri.localhost"),
            &[],
            Instant::now(),
        );
        assert_eq!(max_end.status(), StatusCode::PARTIAL_CONTENT);
    }

    #[test]
    fn a_scene_of_a_thousand_textures_is_all_answered() {
        let pool = ProtocolPool::default();
        let (release, held) = mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(held));
        let (tx, rx) = mpsc::channel();
        for _ in 0..1000 {
            let (held, tx) = (held.clone(), tx.clone());
            pool.serve(
                asked("/image?repo=1&path=a.png"),
                move |_, _| {
                    let _ = lock(&held).recv();
                    Some(Response::new(Vec::new()))
                },
                move |r| tx.send(r.status()).unwrap(),
            );
        }
        drop((release, tx));
        let answered: Vec<_> = rx.iter().collect();
        assert_eq!(answered, vec![StatusCode::OK; 1000]);
    }

    #[test]
    fn files_already_here_never_wait_behind_downloads() {
        let pool = ProtocolPool::default();
        let (release, held) = mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(held));
        let (tx, rx) = mpsc::channel();
        for route in ["/file", "/image"].iter().cycle().take(200) {
            let (held, tx) = (held.clone(), tx.clone());
            pool.serve(
                asked(&format!("{route}?repo=1&path=away.png")),
                move |_, download| {
                    download.then(|| {
                        let _ = lock(&held).recv();
                        Response::new(b"downloaded".to_vec())
                    })
                },
                move |r| tx.send(r.into_body()).unwrap(),
            );
        }
        for route in ["/file", "/image"] {
            let tx = tx.clone();
            pool.serve(
                asked(&format!("{route}?repo=1&path=here.png")),
                |_, _| Some(Response::new(b"here".to_vec())),
                move |r| tx.send(r.into_body()).unwrap(),
            );
            let first = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(first, b"here", "{route}");
        }
        drop((release, tx));
        assert_eq!(rx.iter().filter(|b| b == b"downloaded").count(), 200);
    }

    #[test]
    fn only_a_request_whose_lfs_object_is_away_asks_for_a_download() {
        let repo = TestRepo::init();
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 10\n",
            "a".repeat(64)
        );
        for path in ["a.png", "a.wav", "a.fbx", "a.bin"] {
            repo.write(path, &pointer);
        }
        repo.write("m.gltf", "{}").write("here.png", "\u{89}PNG");
        repo.commit_all("one");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let local = |route: &str| {
            let sep = if route.contains('?') { '&' } else { '?' };
            answer(
                &session,
                &asked(&format!("{route}{sep}repo={id}&at=head")),
                false,
            )
            .map(|r| r.status())
        };

        for route in [
            "/image?path=a.png",
            "/image?path=a.png&max=64",
            "/file?path=a.bin",
            "/audio?path=a.wav",
            "/model?path=a.fbx",
            "/ref?path=m.gltf&ref=a.png",
            "/ref?path=m.gltf&ref=a.bin",
        ] {
            assert_eq!(local(route), None, "{route}");
            assert_eq!(
                local(&format!("{route}&fetch=0")),
                Some(StatusCode::FAILED_DEPENDENCY),
                "{route}, told not to download"
            );
        }
        assert_eq!(local("/image?path=here.png"), Some(StatusCode::OK));
        assert_eq!(local("/file?path=gone.bin"), Some(StatusCode::NOT_FOUND));
        let part = Asked {
            range: Some("bytes=0-3".to_owned()),
            ..asked(&format!("/file?repo={id}&at=head&path=a.bin"))
        };
        assert!(answer(&session, &part, false).is_none(), "a range of it");
    }

    #[test]
    fn a_refused_request_says_so_to_the_page() {
        let origin = |from| {
            let r = service_unavailable(Some(from));
            assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
            r.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .cloned()
        };
        assert_eq!(
            origin("http://tauri.localhost").unwrap(),
            "http://tauri.localhost"
        );
        assert_eq!(origin("https://evil.example"), None);
    }

    #[test]
    fn protocol_pool_starts_lazily_and_runs_jobs_on_named_workers() {
        let pool = ProtocolPool::default();
        assert!(pool.lanes.get().is_none());

        let (tx, rx) = mpsc::channel();
        for i in 0..4 {
            let tx = tx.clone();
            let route = if i % 2 == 0 {
                "/file?repo=1&path=a.wav"
            } else {
                "/image?repo=1&path=a.png"
            };
            pool.serve(
                asked(route),
                |_, _| Some(Response::new(Vec::new())),
                move |_| {
                    let name = std::thread::current().name().unwrap_or("").to_owned();
                    tx.send(name).unwrap();
                },
            );
        }
        drop(tx);

        let names: Vec<String> = rx.iter().collect();
        assert_eq!(names.len(), 4);
        assert!(
            names.iter().any(|n| n.starts_with("gitgud-protocol-fast-")),
            "{names:?}"
        );
        assert!(
            names.iter().any(|n| n.starts_with("gitgud-protocol-slow-")),
            "{names:?}"
        );
    }
}
