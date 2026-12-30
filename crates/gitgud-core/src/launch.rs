use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::cli::no_console_window;
use crate::paths::{inside, plain_path};
use crate::repo::Error;

/// The terminal "Open terminal here" starts (Settings › Tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Terminal {
    /// Windows Terminal's default profile; PowerShell when `wt` isn't installed.
    WindowsTerminal,
    PowerShell,
    GitBash,
    Cmd,
}

/// The editor "Open in editor" starts (Settings › Tools).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Editor {
    VsCode,
    Rider,
    VisualStudio,
    /// Any program, given the file (or the folder) as its one argument.
    Custom {
        program: String,
    },
}

/// One process to start: what the launchers below decide, before anything runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// `args` go as written, already quoted: Explorer splits its command line at commas.
    pub raw_args: bool,
    /// Working directory of the new process.
    pub cwd: PathBuf,
    /// A console program that needs its own window (PowerShell, cmd).
    pub new_console: bool,
}

/// Which terminals and editors this machine has, for the Settings lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchTools {
    pub windows_terminal: bool,
    pub git_bash: bool,
    pub vs_code: bool,
    pub rider: bool,
    pub visual_studio: bool,
}

/// Finds an executable on `PATH` by file name.
pub type OnPath = Box<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// Where tools are found; [`Finder::system`] looks on this machine, tests pass their own.
pub struct Finder {
    pub on_path: OnPath,
    pub git_bash: Option<PathBuf>,
    /// `Code.exe`, started directly: `code.cmd` through `cmd /C` mangles quoted paths.
    pub vs_code: Option<PathBuf>,
    pub rider: Option<PathBuf>,
    pub visual_studio: Option<PathBuf>,
}

impl Finder {
    #[must_use]
    pub fn system() -> Self {
        Self {
            on_path: Box::new(which),
            git_bash: find_git_bash(),
            vs_code: find_vs_code(),
            rider: find_rider(),
            visual_studio: find_visual_studio(),
        }
    }

    #[must_use]
    pub fn tools(&self) -> LaunchTools {
        LaunchTools {
            windows_terminal: (self.on_path)("wt.exe").is_some(),
            git_bash: self.git_bash.is_some(),
            vs_code: self.vs_code.is_some(),
            rider: self.rider.is_some(),
            visual_studio: self.visual_studio.is_some(),
        }
    }
}

/// The nearest folder that exists at or above `target` (a deleted file shows its folder).
fn existing_dir(root: &Path, target: &Path) -> PathBuf {
    let mut at = target.to_path_buf();
    loop {
        if at.is_dir() {
            return at;
        }
        if !at.pop() || !at.starts_with(root) {
            return root.to_path_buf();
        }
    }
}

/// Explorer with `target` selected, or its nearest existing folder opened.
#[must_use]
pub fn reveal(root: &Path, target: &Path) -> Launch {
    let args = if target.is_file() {
        vec![format!("/select,{}", quoted(target))]
    } else {
        vec![quoted(&existing_dir(root, target))]
    };
    Launch {
        program: explorer(),
        args,
        raw_args: true,
        cwd: root.to_path_buf(),
        ..Launch::default()
    }
}

/// One of Windows' own programs by its full path: `start` looks for a bare name in the
/// repo's folder first.
fn system32(program: &str) -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(windows).join("System32").join(program)
}

fn explorer() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(windows).join("explorer.exe")
}

/// A terminal in `target`'s folder (its own folder when it is one).
///
/// # Errors
/// [`Error::Refused`] when Git Bash is chosen and not installed.
pub fn terminal(
    finder: &Finder,
    terminal: Terminal,
    root: &Path,
    target: &Path,
) -> Result<Launch, Error> {
    let dir = existing_dir(root, target);
    let powershell = || Launch {
        program: system32("WindowsPowerShell\\v1.0\\powershell.exe"),
        args: vec!["-NoExit".into(), "-NoLogo".into()],
        cwd: dir.clone(),
        new_console: true,
        ..Launch::default()
    };
    Ok(match terminal {
        Terminal::WindowsTerminal => match (finder.on_path)("wt.exe") {
            // Not the folder itself: wt splits its command line at `;`, even in quotes.
            Some(wt) => Launch {
                program: wt,
                args: vec!["-d".into(), ".".into()],
                cwd: dir.clone(),
                ..Launch::default()
            },
            None => powershell(),
        },
        Terminal::PowerShell => powershell(),
        Terminal::GitBash => Launch {
            program: finder.git_bash.clone().ok_or_else(|| {
                Error::Refused("Git Bash isn't installed (it comes with Git for Windows)".into())
            })?,
            args: vec![format!("--cd={}", windows_path(&dir))],
            cwd: dir.clone(),
            ..Launch::default()
        },
        Terminal::Cmd => Launch {
            program: system32("cmd.exe"),
            args: vec!["/K".into()],
            cwd: dir.clone(),
            new_console: true,
            ..Launch::default()
        },
    })
}

/// The editor on `target`: a file opens in the repo's folder (VS Code, Rider) or alone; a
/// folder opens as a folder.
///
/// # Errors
/// [`Error::Refused`] when the editor isn't installed, or `target` is gone.
pub fn editor(
    finder: &Finder,
    editor: &Editor,
    root: &Path,
    target: &Path,
) -> Result<Launch, Error> {
    if !target.exists() {
        return Err(Error::Refused(format!(
            "{} isn't on disk",
            target.display()
        )));
    }
    let file = target.is_file().then(|| windows_path(target));
    let folder = windows_path(root);
    let missing = |name: &str| {
        Error::Refused(format!(
            "{name} isn't installed; pick another editor in Settings › Tools"
        ))
    };
    let launch = |program: PathBuf, args: Vec<String>| Launch {
        program,
        args,
        cwd: root.to_path_buf(),
        ..Launch::default()
    };
    Ok(match editor {
        Editor::VsCode => {
            let code = finder.vs_code.clone().ok_or_else(|| missing("VS Code"))?;
            let mut args = vec![folder];
            if let Some(file) = file {
                args.extend(["-g".to_owned(), file]);
            }
            launch(code, args)
        }
        Editor::Rider => {
            let rider = finder.rider.clone().ok_or_else(|| missing("Rider"))?;
            launch(rider, vec![file.unwrap_or(folder)])
        }
        Editor::VisualStudio => {
            let vs = finder
                .visual_studio
                .clone()
                .ok_or_else(|| missing("Visual Studio"))?;
            match file {
                Some(file) => launch(vs, vec!["/Edit".into(), file]),
                None => launch(vs, vec![folder]),
            }
        }
        Editor::Custom { program } => {
            let trimmed = program.trim();
            if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
                return Err(Error::Refused(
                    "set the editor's program in Settings › Tools".into(),
                ));
            }
            // A path with spaces may come without its quotes, but then without arguments.
            let whole = Path::new(trimmed);
            let mut args = if whole.is_absolute() && whole.is_file() {
                vec![trimmed.to_owned()]
            } else {
                split_command_line(trimmed)
            };
            if args.is_empty() {
                return Err(Error::Refused(
                    "set the editor's program in Settings › Tools".into(),
                ));
            }
            let program = args.remove(0);
            let exe = if Path::new(&program).is_absolute() {
                let path = PathBuf::from(&program);
                if !path.is_file() {
                    return Err(Error::Refused(format!(
                        "{program} isn't an executable file on disk; pick another editor in Settings › Tools"
                    )));
                }
                path
            } else {
                if program.contains(['/', '\\']) || program.chars().any(char::is_whitespace) {
                    return Err(Error::Refused(format!(
                        "{program} must be a full path to an executable or a program name on PATH"
                    )));
                }
                (finder.on_path)(&program).ok_or_else(|| {
                    Error::Refused(format!(
                        "{program} isn't installed; pick another editor in Settings › Tools"
                    ))
                })?
            };
            args.push(file.unwrap_or(folder));
            launch(exe, args)
        }
    })
}

/// Validates that `url` is an http/https URL free of control/whitespace/quote characters.
///
/// # Errors
/// [`Error::Refused`] for other schemes or invalid characters.
pub fn validate_external_url(url: &str) -> Result<&str, Error> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(Error::Refused(
            "only http and https URLs can be opened".into(),
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '`'))
    {
        return Err(Error::Refused("URL contains invalid characters".into()));
    }
    Ok(trimmed)
}

fn spawn_os_open(arg: &std::ffi::OsStr, kind: &str, url_handler: bool) -> Result<(), Error> {
    #[cfg(target_os = "windows")]
    let mut cmd = if url_handler {
        let mut c = Command::new(system32("rundll32.exe"));
        c.arg("url.dll,FileProtocolHandler").arg(arg);
        c
    } else {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(explorer());
        c.raw_arg(arg);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        if !url_handler {
            c.arg("--");
        }
        c.arg(arg);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        if !url_handler && arg.to_string_lossy().starts_with('-') {
            let mut prefixed = std::ffi::OsString::from("./");
            prefixed.push(arg);
            c.arg(prefixed);
        } else {
            c.arg(arg);
        }
        c
    };
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let child = cmd
        .spawn()
        .map_err(|e| Error::Refused(format!("cannot open {kind}: {e}")))?;
    detach_reap(child);
    Ok(())
}

#[cfg(unix)]
fn detach_reap(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

#[cfg(not(unix))]
fn detach_reap(child: std::process::Child) {
    drop(child);
}

/// Opens an http/https URL in the system browser.
///
/// # Errors
/// [`Error::Refused`] if `url` is invalid or cannot be launched.
pub fn open_external_url(url: &str) -> Result<(), Error> {
    let valid = validate_external_url(url)?;
    spawn_os_open(std::ffi::OsStr::new(valid), "browser", true)
}

/// Extensions that execute code or open shell handlers directly when handed to the OS.
const BLOCKED_OPEN_EXTS: &[&str] = &[
    "exe", "bat", "cmd", "com", "pif", "scr", "msi", "msp", "mst", "ps1", "psm1", "psd1", "vbs",
    "vbe", "js", "jse", "wsf", "wsh", "hta", "lnk", "url", "reg", "msc", "cpl", "jar", "inf",
    "scf", "sh", "command", "app", "dmg", "pkg", "appimage", "desktop", "dll", "ocx",
];

fn is_blocked_open_extension(file: &Path) -> bool {
    let Some(name) = file.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let clean = name.trim_end_matches(['.', ' ']);
    let Some((_, ext)) = clean.rsplit_once('.') else {
        return false;
    };
    BLOCKED_OPEN_EXTS
        .iter()
        .any(|blocked| ext.eq_ignore_ascii_case(blocked))
}

/// Opens `file` in the OS default application.
///
/// # Errors
/// [`Error::Refused`] for executable/script files or when the file cannot be opened.
pub fn open_in_default_app(file: &Path) -> Result<(), Error> {
    if is_blocked_open_extension(file) {
        return Err(Error::Refused(format!(
            "refusing to open executable or script file {} in its default app",
            file.file_name()
                .unwrap_or(file.as_os_str())
                .to_string_lossy()
        )));
    }
    #[cfg(windows)]
    let arg = std::ffi::OsString::from(quoted(file));
    #[cfg(not(windows))]
    let arg = file.as_os_str().to_os_string();
    spawn_os_open(&arg, &file.display().to_string(), false)
}

/// Validates a repository root path sent from the UI as an existing directory on disk.
///
/// # Errors
/// [`Error::Refused`] when `root` is not an existing directory.
pub fn launch_root(root: &str) -> Result<PathBuf, Error> {
    let root = PathBuf::from(root);
    if root.is_dir() {
        Ok(root)
    } else {
        Err(Error::Refused(format!(
            "{} isn't a folder on disk",
            root.display()
        )))
    }
}

/// Opens `path` (or `root`) in the OS file explorer.
///
/// # Errors
/// [`Error::Refused`] if `root` is invalid, `path` escapes it, or spawning fails.
pub fn reveal_in_repo(root: &str, path: Option<&str>) -> Result<(), Error> {
    let root = launch_root(root)?;
    let target = inside(&root, path)?;
    spawn(&reveal(&root, &target))
}

/// Opens `terminal` in `path` (or `root`).
///
/// # Errors
/// [`Error::Refused`] if `root` is invalid, `path` escapes it, the terminal is missing, or spawning fails.
pub fn open_terminal_in_repo(
    finder: &Finder,
    terminal_kind: Terminal,
    root: &str,
    path: Option<&str>,
) -> Result<(), Error> {
    let root = launch_root(root)?;
    let target = inside(&root, path)?;
    spawn(&terminal(finder, terminal_kind, &root, &target)?)
}

/// Opens `path` (or `root`) in `editor_kind`.
///
/// # Errors
/// [`Error::Refused`] if `root` is invalid, `path` escapes it, the editor is missing, or spawning fails.
pub fn open_editor_in_repo(
    finder: &Finder,
    editor_kind: &Editor,
    root: &str,
    path: Option<&str>,
) -> Result<(), Error> {
    let root = launch_root(root)?;
    let target = inside(&root, path)?;
    spawn(&editor(finder, editor_kind, &root, &target)?)
}

/// Starts `launch`, without waiting for it.
///
/// # Errors
/// [`Error::Refused`] with the OS error when it can't start.
pub fn spawn(launch: &Launch) -> Result<(), Error> {
    let mut cmd = if launch.new_console {
        // `start` gives the program its new console's own input; started from here, it would
        // get this process's (none) and close at once.
        let mut start = Command::new(system32("cmd.exe"));
        start.args(["/C", "start", ""]).arg(&launch.program);
        no_console_window(&mut start);
        start
    } else {
        Command::new(&launch.program)
    };
    #[cfg(windows)]
    if launch.raw_args {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(launch.args.join(" "));
    } else {
        cmd.args(&launch.args);
    }
    #[cfg(not(windows))]
    cmd.args(&launch.args);
    cmd.current_dir(&launch.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let child = cmd
        .spawn()
        .map_err(|e| Error::Refused(format!("couldn't start {}: {e}", launch.program.display())))?;
    detach_reap(child);
    Ok(())
}

fn windows_path(p: &Path) -> String {
    plain_path(p).replace('/', "\\")
}

/// `p` in quotes, for Explorer, doubling trailing backslashes so a drive root doesn't escape `"`.
fn quoted(p: &Path) -> String {
    let s = windows_path(p);
    let trailing = s.bytes().rev().take_while(|&b| b == b'\\').count();
    format!("\"{s}{}\"", "\\".repeat(trailing))
}

/// The words of `raw`, one in quotes keeping its spaces.
fn split_command_line(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn which(name: &str) -> Option<PathBuf> {
    which::which(name).ok()
}

fn find_git_bash() -> Option<PathBuf> {
    let from_path = which("git.exe").and_then(|git| {
        // …\Git\cmd\git.exe or …\Git\bin\git.exe → …\Git\git-bash.exe
        git.parent()?.parent().map(|g| g.join("git-bash.exe"))
    });
    from_path
        .into_iter()
        .chain(program_files().map(|p| p.join("Git").join("git-bash.exe")))
        .find(|p| p.is_file())
}

fn find_vs_code() -> Option<PathBuf> {
    let from_path =
        which("code.cmd").and_then(|cmd| Some(cmd.parent()?.parent()?.join("Code.exe")));
    let local = std::env::var_os("LOCALAPPDATA").map(|l| {
        PathBuf::from(l)
            .join("Programs")
            .join("Microsoft VS Code")
            .join("Code.exe")
    });
    from_path
        .into_iter()
        .chain(local)
        .chain(program_files().map(|p| p.join("Microsoft VS Code").join("Code.exe")))
        .find(|p| p.is_file())
}

fn find_rider() -> Option<PathBuf> {
    if let Some(p) = which("rider64.exe") {
        return Some(p);
    }
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roots = program_files()
        .map(|p| p.join("JetBrains"))
        .chain(local.iter().map(|l| l.join("Programs")))
        .chain(
            local
                .iter()
                .map(|l| l.join("JetBrains").join("Toolbox").join("apps")),
        );
    let mut found: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.contains("rider") {
                let exe = e.path().join("bin").join("rider64.exe");
                if exe.is_file() {
                    found.push(exe);
                }
                if let Ok(channels) = std::fs::read_dir(e.path()) {
                    for ch in channels.flatten() {
                        if ch.file_name().to_string_lossy().starts_with("ch-")
                            && let Ok(versions) = std::fs::read_dir(ch.path())
                        {
                            for v in versions.flatten() {
                                let toolbox_exe = v.path().join("bin").join("rider64.exe");
                                if toolbox_exe.is_file() {
                                    found.push(toolbox_exe);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    found.sort();
    found.pop()
}

fn find_visual_studio() -> Option<PathBuf> {
    let installer = program_files()
        .map(|p| {
            p.join("Microsoft Visual Studio")
                .join("Installer")
                .join("vswhere.exe")
        })
        .find(|p| p.is_file())?;
    let mut cmd = Command::new(installer);
    cmd.args(["-latest", "-property", "productPath"]);
    no_console_window(&mut cmd);
    let out = cmd.output().ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    path.is_file().then_some(path)
}

fn program_files() -> impl Iterator<Item = PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finder(on_path: &'static [&'static str]) -> Finder {
        Finder {
            on_path: Box::new(move |name| {
                on_path
                    .contains(&name)
                    .then(|| PathBuf::from(format!("C:\\bin\\{name}")))
            }),
            git_bash: None,
            vs_code: None,
            rider: None,
            visual_studio: None,
        }
    }

    fn with_code() -> Finder {
        Finder {
            vs_code: Some("C:\\Code\\Code.exe".into()),
            ..finder(&[])
        }
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Assets/Scenes")).unwrap();
        std::fs::write(dir.path().join("Assets/Scenes/Lobby.unity"), "x").unwrap();
        dir
    }

    #[test]
    fn explorer_selects_a_file_and_opens_the_nearest_folder_of_a_deleted_one() {
        let dir = repo();
        let root = dir.path();
        let file = root.join("Assets/Scenes/Lobby.unity");
        let selected = reveal(root, &file);
        assert!(selected.raw_args);
        assert_eq!(
            selected.args,
            [format!("/select,\"{}\"", windows_path(&file))]
        );
        let gone = root.join("Assets/Scenes/Gone/Old.unity");
        assert_eq!(
            reveal(root, &gone).args,
            [format!("\"{}\"", windows_path(&root.join("Assets/Scenes")))]
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_new_console_reads_its_own_keyboard() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("check.ps1"),
            "[Console]::IsInputRedirected | Out-File -Encoding ascii part.txt\nMove-Item part.txt out.txt",
        )
        .unwrap();
        let args = [
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            "check.ps1",
        ];
        spawn(&Launch {
            program: "powershell.exe".into(),
            args: args.map(str::to_owned).to_vec(),
            cwd: dir.path().to_path_buf(),
            new_console: true,
            ..Launch::default()
        })
        .unwrap();
        let out = dir.path().join("out.txt");
        let started = std::time::Instant::now();
        while !out.exists() && started.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(std::fs::read_to_string(out).unwrap().trim(), "False");
    }

    #[cfg(windows)]
    #[test]
    fn a_console_starts_from_windows_never_from_a_program_in_the_repo() {
        let dir = repo();
        for kind in [
            Terminal::PowerShell,
            Terminal::Cmd,
            Terminal::WindowsTerminal,
        ] {
            let program = terminal(&finder(&[]), kind, dir.path(), dir.path())
                .unwrap()
                .program;
            assert!(program.is_absolute() && program.is_file(), "{program:?}");
        }
    }

    #[test]
    fn windows_terminal_opens_in_the_file_s_folder_or_powershell_without_it() {
        let dir = repo();
        let root = dir.path();
        let file = root.join("Assets/Scenes/Lobby.unity");
        let wt = terminal(&finder(&["wt.exe"]), Terminal::WindowsTerminal, root, &file).unwrap();
        assert_eq!(wt.program, PathBuf::from("C:\\bin\\wt.exe"));
        assert_eq!(wt.args, ["-d", "."]);
        assert_eq!(wt.cwd, root.join("Assets/Scenes"));
        let fallback = terminal(&finder(&[]), Terminal::WindowsTerminal, root, &file).unwrap();
        assert!(fallback.program.ends_with("powershell.exe"));
        assert!(fallback.new_console);
        assert_eq!(fallback.cwd, root.join("Assets/Scenes"));
        assert!(matches!(
            terminal(&finder(&[]), Terminal::GitBash, root, root),
            Err(Error::Refused(_))
        ));
    }

    #[test]
    fn editors_open_the_repo_folder_with_the_file() {
        let dir = repo();
        let root = dir.path();
        let file = root.join("Assets/Scenes/Lobby.unity");
        let code = editor(&with_code(), &Editor::VsCode, root, &file).unwrap();
        assert_eq!(code.program, PathBuf::from("C:\\Code\\Code.exe"));
        assert_eq!(
            code.args,
            [windows_path(root), "-g".into(), windows_path(&file)]
        );
        let folder = editor(&with_code(), &Editor::VsCode, root, root).unwrap();
        assert_eq!(
            folder.args,
            [windows_path(root)],
            "a folder opens without -g"
        );
        assert!(matches!(
            editor(&finder(&[]), &Editor::VsCode, root, &file),
            Err(Error::Refused(_))
        ));
        assert!(matches!(
            editor(&with_code(), &Editor::VsCode, root, &root.join("gone.cs")),
            Err(Error::Refused(_))
        ));

        let custom_exe = dir.path().join("notepad++.exe");
        std::fs::write(&custom_exe, b"bin").unwrap();
        let custom_quoted = format!("\"{}\"", custom_exe.display());
        let custom = editor(
            &finder(&[]),
            &Editor::Custom {
                program: custom_quoted,
            },
            root,
            &file,
        )
        .unwrap();
        assert_eq!(custom.program, custom_exe);
        assert_eq!(custom.args, [windows_path(&file)]);
        for bad in [
            " ",
            "cmd.exe /c evil",
            "missing-editor.exe",
            "C:\\no\\such\\editor.exe",
        ] {
            assert!(
                matches!(
                    editor(
                        &finder(&[]),
                        &Editor::Custom {
                            program: bad.into()
                        },
                        root,
                        &file
                    ),
                    Err(Error::Refused(_))
                ),
                "{bad}"
            );
        }

        let vs = Finder {
            visual_studio: Some("C:\\VS\\devenv.exe".into()),
            ..finder(&[])
        };
        assert_eq!(
            editor(&vs, &Editor::VisualStudio, root, &file)
                .unwrap()
                .args,
            ["/Edit".to_owned(), windows_path(&file)]
        );
    }

    #[test]
    fn a_custom_editor_keeps_its_arguments() {
        let dir = repo();
        let root = dir.path();
        let file = root.join("Assets/Scenes/Lobby.unity");
        let exe = root.join("My Editor.exe");
        std::fs::write(&exe, b"bin").unwrap();
        let open = |program: String| {
            let started = editor(&finder(&["code"]), &Editor::Custom { program }, root, &file);
            started.map(|l| (l.program, l.args)).unwrap()
        };
        let (path, file) = (exe.display(), windows_path(&file));
        assert_eq!(
            open("code -n --profile \"Game work\"".into()),
            (
                PathBuf::from("C:\\bin\\code"),
                ["-n", "--profile", "Game work", &file]
                    .map(str::to_owned)
                    .to_vec()
            )
        );
        assert_eq!(
            open(format!("\"{path}\" -n")),
            (exe.clone(), vec!["-n".into(), file.clone()])
        );
        assert_eq!(open(path.to_string()), (exe.clone(), vec![file]));
    }

    #[test]
    fn tools_report_what_is_installed() {
        let f = Finder {
            git_bash: Some("C:\\Git\\git-bash.exe".into()),
            ..finder(&["wt.exe"])
        };
        assert_eq!(
            f.tools(),
            LaunchTools {
                windows_terminal: true,
                git_bash: true,
                vs_code: false,
                rider: false,
                visual_studio: false
            }
        );
    }

    #[test]
    fn validates_external_urls() {
        assert_eq!(
            validate_external_url(" https://github.com/a/b ").unwrap(),
            "https://github.com/a/b"
        );
        assert_eq!(
            validate_external_url("http://example.com").unwrap(),
            "http://example.com"
        );
        assert!(validate_external_url("file:///c:/windows/win.ini").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("https://example.com/a b").is_err());
        assert!(validate_external_url("https://example.com/\"quote\"").is_err());
    }

    #[test]
    fn hardens_reveal_quoting_and_default_app_extensions() {
        let dir = repo();
        assert!(reveal(dir.path(), dir.path()).program.is_absolute());
        assert_eq!(quoted(Path::new("C:\\")), "\"C:\\\\\"");
        assert_eq!(quoted(Path::new("C:\\work\\repo")), "\"C:\\work\\repo\"");
        for bad in ["run.exe", "setup.BAT", "script.ps1", "drop.lnk", "x.vbs"] {
            let err = open_in_default_app(&dir.path().join(bad)).unwrap_err();
            assert!(matches!(err, Error::Refused(_)), "{bad}: {err:?}");
        }
    }

    /// Prints what this machine has: `cargo test -p gitgud-core --lib detects_tools_here -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads this machine's installs"]
    fn detects_tools_here() {
        let f = Finder::system();
        println!("{:?}", f.tools());
        println!(
            "git bash {:?} · code {:?} · rider {:?} · vs {:?}",
            f.git_bash, f.vs_code, f.rider, f.visual_studio
        );
    }
}
