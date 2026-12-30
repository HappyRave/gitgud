use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde::Serialize;

use crate::cli::{GitCli, no_console_window};
use crate::paths::plain_path;
use crate::remote_url::SshTarget;
use crate::repo::Error;
use crate::sync::map_bounded;

/// `ssh` and `ssh-keygen` runs at the same time, at most.
const SSH_PROCESSES: usize = 6;

/// The OpenSSH tools git runs for SSH remotes, and the `.ssh` folder they read.
#[derive(Debug, Clone)]
pub struct Ssh {
    /// Folder of `ssh` / `ssh-keygen` / …; `None` runs them from PATH.
    bin: Option<PathBuf>,
    home: PathBuf,
    dir: PathBuf,
    /// `-F` for `ssh`: tests point it at their own config.
    config: Option<PathBuf>,
}

/// A key pair in the `.ssh` folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SshKey {
    /// File name of the private key.
    pub name: String,
    pub path: String,
    pub kind: String,
    pub bits: u32,
    pub fingerprint: String,
    pub comment: String,
    /// The private key is encrypted: git's ssh can only use it through an agent.
    pub passphrase: bool,
    /// The agent holds it.
    pub loaded: bool,
    pub public_key: String,
}

/// A host git reaches over SSH: a remote's, or one `~/.ssh/config` names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SshHost {
    pub target: SshTarget,
    /// Remotes of the open repository that use it.
    pub remotes: Vec<String>,
    /// Names of the `.ssh` keys ssh offers this host, in order.
    pub keys: Vec<String>,
    /// `~/.ssh/config` has a `Host` block for exactly this name.
    pub configured: bool,
    /// `known_hosts` has its host key.
    pub known: bool,
}

/// What Settings › SSH shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SshOverview {
    pub client: String,
    pub version: String,
    pub dir: String,
    pub agent: bool,
    pub keys: Vec<SshKey>,
    pub hosts: Vec<SshHost>,
}

/// How a test login went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SshTest {
    pub ok: bool,
    /// Refused because `known_hosts` lacks the server's key.
    pub unknown_host: bool,
    pub message: String,
}

/// A server host key, as `ssh-keyscan` saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HostKey {
    pub line: String,
    pub kind: String,
    pub fingerprint: String,
}

/// What `ssh -G` says about a host.
struct Resolved {
    hostname: String,
    port: u16,
    /// The key files it tries, in order.
    identities: Vec<PathBuf>,
}

const EXE: &str = std::env::consts::EXE_SUFFIX;

impl Ssh {
    /// The ssh that `git` runs: the one shipped beside it (`usr/bin` in Git for Windows and
    /// MinGit), else PATH's. `.ssh` is under `HOME`, else the user profile, as for git's ssh.
    ///
    /// # Errors
    /// [`Error::Refused`] when no home folder is set.
    pub fn for_git(git: &GitCli) -> Result<Self, Error> {
        let beside = git
            .path()
            .ancestors()
            .map(|a| a.join("usr").join("bin"))
            .find(|b| b.join(format!("ssh{EXE}")).is_file());
        let bin = beside.or_else(|| {
            which::which("ssh")
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
        });
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .ok_or_else(|| Error::Refused("No home folder is set, so there's no .ssh.".into()))?;
        Ok(Self {
            bin,
            dir: home.join(".ssh"),
            home,
            config: None,
        })
    }

    fn tool(&self, name: &str) -> Command {
        let program = self
            .bin
            .as_ref()
            .map_or_else(|| PathBuf::from(name), |b| b.join(format!("{name}{EXE}")));
        let mut cmd = Command::new(program);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        no_console_window(&mut cmd);
        cmd
    }

    fn ssh(&self) -> Command {
        let mut cmd = self.tool("ssh");
        if let Some(config) = &self.config {
            cmd.arg("-F").arg(posix(config));
        }
        cmd
    }

    fn config_path(&self) -> PathBuf {
        self.config
            .clone()
            .unwrap_or_else(|| self.dir.join("config"))
    }

    fn known_hosts(&self) -> PathBuf {
        self.dir.join("known_hosts")
    }

    /// Key `name` in the `.ssh` folder; refuses anything that would leave it.
    fn key_path(&self, name: &str) -> Result<PathBuf, Error> {
        let valid = !name.is_empty()
            && name != "."
            && name != ".."
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if valid {
            Ok(self.dir.join(name))
        } else {
            Err(Error::Refused(format!(
                "\"{name}\" isn't a key file name: use letters, digits, '.', '_' and '-'."
            )))
        }
    }

    /// The client, agent, keys, and the hosts of `remotes` plus those `~/.ssh/config` names.
    ///
    /// # Errors
    /// [`Error::Read`] if `ssh` can't run.
    pub fn overview(&self, remotes: &[(SshTarget, String)]) -> Result<SshOverview, Error> {
        let version = run(self.tool("ssh").arg("-V"))?;
        let version = text(&version).lines().next().unwrap_or_default().to_owned();
        let agent_out = run(self.tool("ssh-add").arg("-l"))?;
        let agent = matches!(agent_out.status.code(), Some(0 | 1));
        let loaded = if agent_out.status.success() {
            text(&agent_out)
        } else {
            String::new()
        };
        let mut keys = self.keys()?;
        for key in &mut keys {
            key.loaded = loaded.contains(&key.fingerprint);
        }
        let mut targets: Vec<(SshTarget, Vec<String>)> = Vec::new();
        for (target, remote) in remotes {
            match targets.iter_mut().find(|(t, _)| same_host(t, target)) {
                Some((_, names)) if !names.contains(remote) => names.push(remote.clone()),
                Some(_) => {}
                None => targets.push((target.clone(), vec![remote.clone()])),
            }
        }
        let config = std::fs::read_to_string(self.config_path()).unwrap_or_default();
        for host in config_hosts(&config) {
            let target = SshTarget {
                user: None,
                host,
                port: None,
            };
            if !targets.iter().any(|(t, _)| same_host(t, &target)) {
                targets.push((target, Vec::new()));
            }
        }
        let hosts = map_bounded(&targets, SSH_PROCESSES, |(target, remotes)| {
            let configured = config_hosts(&config).any(|h| h.eq_ignore_ascii_case(&target.host));
            self.host(target.clone(), remotes.clone(), configured, &keys)
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
        Ok(SshOverview {
            client: self.bin.as_ref().map_or_else(
                || "ssh".to_owned(),
                |b| b.join(format!("ssh{EXE}")).display().to_string(),
            ),
            version,
            dir: self.dir.display().to_string(),
            agent,
            keys,
            hosts,
        })
    }

    fn host(
        &self,
        target: SshTarget,
        remotes: Vec<String>,
        configured: bool,
        keys: &[SshKey],
    ) -> Result<SshHost, Error> {
        let at = self.resolve(&target)?;
        let offered = at
            .identities
            .iter()
            .filter_map(|path| keys.iter().find(|k| same_path(Path::new(&k.path), path)))
            .map(|k| k.name.clone())
            .collect();
        let known = run(self
            .tool("ssh-keygen")
            .arg("-F")
            .arg(host_token(&at.hostname, at.port))
            .arg("-f")
            .arg(posix(&self.known_hosts())))?
        .status
        .success();
        Ok(SshHost {
            target,
            remotes,
            keys: offered,
            configured,
            known,
        })
    }

    /// Where ssh really goes for `target`, once `~/.ssh/config` is read.
    fn resolve(&self, target: &SshTarget) -> Result<Resolved, Error> {
        let out = run(self.ssh().arg("-G").args(destination(target)?))?;
        if !out.status.success() {
            return Err(Error::Read(format!(
                "ssh -G {}: {}",
                target.host,
                text(&out)
            )));
        }
        let mut at = Resolved {
            hostname: target.host.clone(),
            port: 22,
            identities: Vec::new(),
        };
        for line in text(&out).lines() {
            match line.split_once(' ') {
                Some(("hostname", value)) => value.clone_into(&mut at.hostname),
                Some(("port", value)) => at.port = value.parse().unwrap_or(22),
                Some(("identityfile", value)) => at.identities.push(self.expand(value)),
                _ => {}
            }
        }
        validate_host(&at.hostname)?;
        Ok(at)
    }

    fn expand(&self, path: &str) -> PathBuf {
        match path.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None => PathBuf::from(normalize_msys_path(path)),
        }
    }

    /// The key pairs in the `.ssh` folder (a private key with its `.pub` beside it); a `.pub`
    /// that isn't a public key is left out.
    ///
    /// # Errors
    /// [`Error::Read`] if the folder can't be listed or `ssh-keygen` can't run.
    pub fn keys(&self) -> Result<Vec<SshKey>, Error> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::Read(format!("{}: {e}", self.dir.display()))),
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                e.file_name()
                    .to_str()?
                    .strip_suffix(".pub")
                    .map(str::to_owned)
            })
            .filter(|n| self.dir.join(n).is_file())
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        map_bounded(&names, SSH_PROCESSES, |n| self.key(n))
            .into_iter()
            .filter_map(Result::transpose)
            .collect()
    }

    /// Key pair `name`; `None`, logged, when its `.pub` can't be read as a key.
    fn key(&self, name: &str) -> Result<Option<SshKey>, Error> {
        let path = self.dir.join(name);
        let public = path.with_file_name(format!("{name}.pub"));
        let public_key = match std::fs::read(&public) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).trim().to_owned(),
            Err(e) => {
                eprintln!("gitgud: {}: {e}", public.display());
                return Ok(None);
            }
        };
        let listed = run(self
            .tool("ssh-keygen")
            .arg("-l")
            .arg("-f")
            .arg(posix(&public)))?;
        let Some((bits, fingerprint, comment, kind)) = parse_fingerprint(&text(&listed)) else {
            eprintln!("gitgud: {}: {}", public.display(), text(&listed));
            return Ok(None);
        };
        let open = run(self
            .tool("ssh-keygen")
            .args(["-y", "-P", ""])
            .arg("-f")
            .arg(posix(&path)))?;
        Ok(Some(SshKey {
            name: name.to_owned(),
            path: path.display().to_string(),
            kind,
            bits,
            fingerprint,
            comment,
            passphrase: !open.status.success(),
            loaded: false,
            public_key,
        }))
    }

    /// Logs in to `target` without a shell, as git would, or with only key `key`.
    ///
    /// # Errors
    /// [`Error::Refused`] for a bad key name, [`Error::Read`] if `ssh` can't run.
    pub fn test(&self, target: &SshTarget, key: Option<&str>) -> Result<SshTest, Error> {
        let mut cmd = self.ssh();
        cmd.args(["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]);
        if let Some(key) = key {
            cmd.arg("-i")
                .arg(posix(&self.key_path(key)?))
                .args(["-o", "IdentitiesOnly=yes"]);
        }
        let out = run(cmd.args(destination(target)?))?;
        Ok(test_outcome(out.status.code(), &text(&out)))
    }

    /// The host keys the server behind `target` presents now.
    ///
    /// # Errors
    /// [`Error::Read`] when the server can't be reached or shows no key.
    pub fn scan(&self, target: &SshTarget) -> Result<Vec<HostKey>, Error> {
        let Resolved { hostname, port, .. } = self.resolve(target)?;
        let mut cmd = self.tool("ssh-keyscan");
        cmd.args(["-T", "10", "-p", &port.to_string(), "--", &hostname]);
        let out = run(&mut cmd)?;
        let lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_owned)
            .collect();
        if lines.is_empty() {
            return Err(Error::Read(format!(
                "{hostname} showed no host key: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        self.host_keys(lines)
    }

    /// `known_hosts` lines with the fingerprint of each.
    fn host_keys(&self, lines: Vec<String>) -> Result<Vec<HostKey>, Error> {
        let mut keygen = self.tool("ssh-keygen");
        keygen.args(["-l", "-f", "-"]).stdin(Stdio::piped());
        let mut child = keygen
            .spawn()
            .map_err(|e| Error::Read(format!("ssh-keygen: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(lines.join("\n").as_bytes())
                .map_err(|e| Error::Read(format!("ssh-keygen: {e}")))?;
        }
        let listed = child
            .wait_with_output()
            .map_err(|e| Error::Read(format!("ssh-keygen: {e}")))?;
        let prints: Vec<_> = text(&listed)
            .lines()
            .filter_map(parse_fingerprint)
            .collect();
        if prints.len() != lines.len() {
            return Err(Error::Read(format!("ssh-keygen: {}", text(&listed))));
        }
        Ok(lines
            .into_iter()
            .zip(prints)
            .map(|(line, (_, fingerprint, _, kind))| HostKey {
                line,
                kind,
                fingerprint,
            })
            .collect())
    }

    /// Adds `lines` (from [`Ssh::scan`] of `target`) to `known_hosts`.
    ///
    /// # Errors
    /// [`Error::Refused`] for a line that isn't `target`'s key, [`Error::Read`] if the file
    /// can't be written.
    pub fn trust(&self, target: &SshTarget, lines: &[String]) -> Result<(), Error> {
        let at = self.resolve(target)?;
        let token = host_token(&at.hostname, at.port);
        if lines.is_empty()
            || lines.iter().any(|l| {
                l.contains(['\n', '\r'])
                    || l.split_whitespace().count() < 3
                    || l.split_whitespace().next() != Some(&token)
            })
        {
            return Err(Error::Refused(format!(
                "Those aren't host keys of {token}."
            )));
        }
        let path = self.known_hosts();
        let before = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(Error::Read(format!("{}: {e}", path.display()))),
        };
        let existing: std::collections::HashSet<&str> = before
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let new_lines: Vec<&str> = lines
            .iter()
            .map(|l| l.trim())
            .filter(|l| !existing.contains(*l))
            .collect();
        if new_lines.is_empty() {
            return Ok(());
        }
        let mut content = before;
        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        for line in new_lines {
            content.push_str(line);
            content.push('\n');
        }
        write_ssh_file_atomic(&self.dir, &path, content.as_bytes())
    }

    /// Makes ssh use only key `key` for `host`, in `~/.ssh/config`.
    ///
    /// # Errors
    /// [`Error::Refused`] for a key that isn't there or an invalid host, [`Error::Read`] if
    /// the config can't be written.
    pub fn use_key(&self, host: &str, key: &str) -> Result<(), Error> {
        let host = validate_host(host)?;
        let path = self.key_path(key)?;
        if !path.is_file() {
            return Err(Error::Refused(format!("No key \"{key}\" for \"{host}\".")));
        }
        let identity = if self.config.is_none() {
            format!("~/.ssh/{key}")
        } else {
            posix(&path)
        };
        let config = self.config_path();
        let before = match std::fs::read_to_string(&config) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(Error::Read(format!("{}: {e}", config.display()))),
        };
        let updated = with_identity(&before, host, &identity);
        write_ssh_file_atomic(&self.dir, &config, updated.as_bytes())
    }

    /// Creates an ed25519 key pair `name` without a passphrase.
    ///
    /// # Errors
    /// [`Error::Refused`] for a bad or taken name, else `ssh-keygen`'s error.
    pub fn generate(&self, name: &str, comment: &str) -> Result<SshKey, Error> {
        let path = self.key_path(name)?;
        if name.ends_with(".pub")
            || path.exists()
            || path.with_file_name(format!("{name}.pub")).exists()
        {
            return Err(Error::Refused(format!(
                "{name} is already taken in {}.",
                self.dir.display()
            )));
        }
        ensure_ssh_dir(&self.dir)?;
        let out = run(self
            .tool("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", comment.trim()])
            .arg("-f")
            .arg(posix(&path)))?;
        if !out.status.success() {
            return Err(Error::Read(format!("ssh-keygen: {}", text(&out))));
        }
        self.key(name)?
            .ok_or_else(|| Error::Read(format!("ssh-keygen wrote no readable {name}.pub")))
    }
}

#[cfg(test)]
impl Ssh {
    fn in_dir(dir: &Path) -> Self {
        let git = GitCli::new(&crate::git::locate().unwrap());
        std::fs::write(dir.join("config"), "").unwrap();
        Self {
            dir: dir.to_path_buf(),
            home: dir.to_path_buf(),
            config: Some(dir.join("config")),
            ..Self::for_git(&git).unwrap()
        }
    }
}

fn run(cmd: &mut Command) -> Result<Output, Error> {
    cmd.output()
        .map_err(|e| Error::Read(format!("{}: {e}", cmd.get_program().to_string_lossy())))
}

/// stdout and stderr, trimmed.
fn text(out: &Output) -> String {
    let mut all = String::from_utf8_lossy(&out.stdout).into_owned();
    all.push_str(&String::from_utf8_lossy(&out.stderr));
    all.trim().to_owned()
}

fn ensure_ssh_dir(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir).map_err(|e| Error::Read(format!("{}: {e}", dir.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| Error::Read(format!("{}: {e}", dir.display())))?;
    }
    Ok(())
}

fn write_ssh_file_atomic(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), Error> {
    ensure_ssh_dir(dir)?;
    crate::atomic_file::write_atomic_mode(path, bytes, true, Some(0o600))
        .map_err(|e| Error::Read(format!("{}: {e}", path.display())))
}

fn validate_host(host: &str) -> Result<&str, Error> {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '*' | '?' | '!'))
    {
        return Err(Error::Refused(format!("invalid SSH host: {host:?}")));
    }
    Ok(trimmed)
}

/// A path as msys tools take it.
fn posix(path: &Path) -> String {
    plain_path(path).replace('\\', "/")
}

fn normalize_msys_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b'/' {
        return format!("{}:{}", (bytes[1] as char).to_ascii_uppercase(), &raw[2..]);
    }
    if bytes.len() == 2 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() {
        return format!("{}:/", (bytes[1] as char).to_ascii_uppercase());
    }
    raw.to_owned()
}

fn destination(target: &SshTarget) -> Result<Vec<String>, Error> {
    let host = validate_host(&target.host)?;
    let user = match target.user.as_deref() {
        Some(u) => {
            let u = u.trim();
            if u.is_empty()
                || u.starts_with('-')
                || u.contains(|c: char| c.is_whitespace() || c.is_control() || c == '@')
            {
                return Err(Error::Refused(format!("invalid SSH user: {u:?}")));
            }
            u
        }
        None => "git",
    };
    let mut args = Vec::new();
    if let Some(port) = target.port {
        args.push("-p".to_owned());
        args.push(port.to_string());
    }
    args.push("--".to_owned());
    args.push(format!("{user}@{host}"));
    Ok(args)
}

fn same_host(a: &SshTarget, b: &SshTarget) -> bool {
    a.host.eq_ignore_ascii_case(&b.host) && a.port.unwrap_or(22) == b.port.unwrap_or(22)
}

fn same_path(a: &Path, b: &Path) -> bool {
    let pa = normalize_msys_path(&posix(a));
    let pb = normalize_msys_path(&posix(b));
    pa.eq_ignore_ascii_case(&pb)
}

/// How `known_hosts` names a host.
fn host_token(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

/// `256 SHA256:abc comment words (ED25519)` → bits, fingerprint, comment, kind.
fn parse_fingerprint(line: &str) -> Option<(u32, String, String, String)> {
    let line = line.lines().next()?.trim();
    let (bits, rest) = line.split_once(' ')?;
    let (fingerprint, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (comment, kind) = match rest.rsplit_once(" (") {
        Some((c, k)) => (c, k.trim_end_matches(')')),
        None => ("", rest.trim_start_matches('(').trim_end_matches(')')),
    };
    Some((
        bits.parse().ok()?,
        fingerprint.to_owned(),
        comment.to_owned(),
        kind.to_owned(),
    ))
}

fn test_outcome(code: Option<i32>, message: &str) -> SshTest {
    SshTest {
        ok: code.is_some_and(|c| c != 255),
        unknown_host: message.contains("Host key verification failed")
            || message.contains("host key is known"),
        message: message.to_owned(),
    }
}

/// A config line's keyword (lowercased) and value.
fn keyword(line: &str) -> Option<(String, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let split = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let (key, rest) = line.split_at(split);
    let value = rest.trim_start().strip_prefix('=').unwrap_or(rest).trim();
    Some((key.to_ascii_lowercase(), value))
}

fn starts_block(line: &str) -> bool {
    keyword(line).is_some_and(|(k, _)| k == "host" || k == "match")
}

/// Plain host names in `Host` lines (no wildcards, negations, or leading `-`).
fn config_hosts(config: &str) -> impl Iterator<Item = String> + '_ {
    config
        .lines()
        .filter_map(keyword)
        .filter(|(k, _)| k == "host")
        .flat_map(|(_, v)| v.split_whitespace())
        .filter(|h| validate_host(h).is_ok())
        .map(str::to_owned)
}

/// `config` with `Host <host>` using only `identity`: its block's identity lines replaced, or
/// a new block before the first `Host` / `Match`, so it comes ahead of catch-all blocks.
fn with_identity(config: &str, host: &str, identity: &str) -> String {
    let nl = if config.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let identity = if identity.contains(' ') {
        format!("\"{identity}\"")
    } else {
        identity.to_owned()
    };
    let lines: Vec<&str> = config.lines().collect();
    let own = lines.iter().position(|l| {
        keyword(l).is_some_and(|(k, v)| {
            k == "host" && {
                let mut words = v.split_whitespace();
                words.next().is_some_and(|h| h.eq_ignore_ascii_case(host)) && words.next().is_none()
            }
        })
    });
    let first_block = lines.iter().position(|l| starts_block(l));
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 4);
    if let Some(start) = own
        && first_block.is_none_or(|first| first == start)
    {
        let end = lines[start + 1..]
            .iter()
            .position(|l| starts_block(l))
            .map_or(lines.len(), |i| start + 1 + i);
        let indent = lines[start + 1..end]
            .iter()
            .find(|l| keyword(l).is_some())
            .map_or("  ", |l| &l[..l.len() - l.trim_start().len()]);
        out.extend(lines[..=start].iter().map(|l| (*l).to_owned()));
        out.push(format!("{indent}IdentityFile {identity}"));
        out.push(format!("{indent}IdentitiesOnly yes"));
        out.extend(
            lines[start + 1..end]
                .iter()
                .filter(|l| {
                    !keyword(l).is_some_and(|(k, _)| k == "identityfile" || k == "identitiesonly")
                })
                .map(|l| (*l).to_owned()),
        );
        out.extend(lines[end..].iter().map(|l| (*l).to_owned()));
    } else {
        let block = [
            format!("Host {host}"),
            format!("  IdentityFile {identity}"),
            "  IdentitiesOnly yes".to_owned(),
        ];
        match first_block {
            Some(at) => {
                let own_range = own.map(|start| {
                    let end = lines[start + 1..]
                        .iter()
                        .position(|l| starts_block(l))
                        .map_or(lines.len(), |i| start + 1 + i);
                    start + 1..end
                });
                out.extend(lines[..at].iter().map(|l| (*l).to_owned()));
                out.extend(block);
                out.push(String::new());
                out.extend(lines[at..].iter().enumerate().filter_map(|(offset, l)| {
                    let idx = at + offset;
                    let strip_identity = own_range.as_ref().is_some_and(|r| r.contains(&idx))
                        && keyword(l)
                            .is_some_and(|(k, _)| k == "identityfile" || k == "identitiesonly");
                    (!strip_identity).then(|| (*l).to_owned())
                }));
            }
            None => {
                out.extend(lines.iter().map(|l| (*l).to_owned()));
                if out.last().is_some_and(|l| !l.trim().is_empty()) {
                    out.push(String::new());
                }
                out.extend(block);
            }
        }
    }
    let mut text = out.join(nl);
    text.push_str(nl);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(host: &str) -> SshTarget {
        SshTarget {
            user: Some("git".into()),
            host: host.into(),
            port: None,
        }
    }

    #[test]
    fn points_a_host_at_one_key() {
        assert_eq!(
            with_identity("", "bitbucket.org", "~/.ssh/bb"),
            "Host bitbucket.org\n  IdentityFile ~/.ssh/bb\n  IdentitiesOnly yes\n"
        );
        let max = "host github.com\n HostName github.com\n IdentityFile ~/.ssh/github_workstation2_2024\n \n";
        assert_eq!(
            with_identity(max, "bitbucket.org", "~/.ssh/bb"),
            "Host bitbucket.org\n  IdentityFile ~/.ssh/bb\n  IdentitiesOnly yes\n\nhost github.com\n HostName github.com\n IdentityFile ~/.ssh/github_workstation2_2024\n \n",
            "ahead of the other blocks"
        );
        assert_eq!(
            with_identity(max, "github.com", "~/.ssh/new key"),
            "host github.com\n IdentityFile \"~/.ssh/new key\"\n IdentitiesOnly yes\n HostName github.com\n \n",
            "its own block's identities replaced, indent kept"
        );
        let global =
            "ServerAliveInterval 60\r\nHost *\r\n  IdentitiesOnly=no\r\nHost a b\r\n  User x\r\n";
        assert_eq!(
            with_identity(global, "a", "~/.ssh/k"),
            "ServerAliveInterval 60\r\nHost a\r\n  IdentityFile ~/.ssh/k\r\n  IdentitiesOnly yes\r\n\r\nHost *\r\n  IdentitiesOnly=no\r\nHost a b\r\n  User x\r\n",
            "global lines stay global, CRLF kept, a shared block left alone"
        );
        assert_eq!(
            with_identity("User me\n", "z", "k"),
            "User me\n\nHost z\n  IdentityFile k\n  IdentitiesOnly yes\n"
        );
        assert_eq!(
            config_hosts("Host github.com *.corp !x\nMatch all\nhost=bitbucket.org\n")
                .collect::<Vec<_>>(),
            ["github.com", "bitbucket.org"]
        );
    }

    #[test]
    fn reads_fingerprints_and_outcomes() {
        assert_eq!(
            parse_fingerprint("256 SHA256:abc max@pc work (ED25519)\n"),
            Some((
                256,
                "SHA256:abc".into(),
                "max@pc work".into(),
                "ED25519".into()
            ))
        );
        assert_eq!(
            parse_fingerprint("3072 SHA256:xyz no comment (RSA)").map(|p| p.3),
            Some("RSA".into())
        );
        assert_eq!(parse_fingerprint("not a key"), None);

        let denied = test_outcome(
            Some(255),
            "git@bitbucket.org: Permission denied (publickey).",
        );
        assert!(!denied.ok && !denied.unknown_host);
        assert!(test_outcome(Some(1), "Hi Max! You've successfully authenticated").ok);
        assert!(test_outcome(Some(0), "authenticated via ssh key.").ok);
        assert!(test_outcome(Some(255), "Host key verification failed.").unknown_host);
        assert!(!test_outcome(None, "").ok);
        assert_eq!(host_token("h", 22), "h");
        assert_eq!(host_token("h", 2222), "[h]:2222");
    }

    #[test]
    fn generates_lists_and_routes_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = Ssh::in_dir(tmp.path());
        assert!(ssh.keys().unwrap().is_empty());

        let key = ssh.generate("work_key", "max@studio").unwrap();
        assert_eq!(key.kind, "ED25519");
        assert_eq!(key.comment, "max@studio");
        assert!(key.fingerprint.starts_with("SHA256:"));
        assert!(key.public_key.starts_with("ssh-ed25519 "));
        assert!(!key.passphrase);
        assert!(matches!(
            ssh.generate("work_key", ""),
            Err(Error::Refused(_))
        ));
        assert!(matches!(ssh.generate("../x", ""), Err(Error::Refused(_))));

        let locked = tmp.path().join("locked");
        let out = run(ssh
            .tool("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "secret phrase", "-C", "", "-f"])
            .arg(posix(&locked)))
        .unwrap();
        assert!(out.status.success(), "{}", text(&out));
        std::fs::write(tmp.path().join("orphan.pub"), "ssh-ed25519 AAAA x").unwrap();
        for (name, public) in [("notes", b"not a key".as_slice()), ("bad", b"\xff\xfe")] {
            std::fs::write(tmp.path().join(name), "x").unwrap();
            std::fs::write(tmp.path().join(format!("{name}.pub")), public).unwrap();
        }

        let keys = ssh.keys().unwrap();
        let names: Vec<_> = keys.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(
            names,
            ["locked", "work_key"],
            "a .pub without its key, or that isn't one, isn't a pair"
        );
        assert!(keys[0].passphrase);

        ssh.use_key("example.invalid", "work_key").unwrap();
        assert!(matches!(
            ssh.use_key("example.invalid", "nope"),
            Err(Error::Refused(_))
        ));
        let overview = ssh
            .overview(&[(target("example.invalid"), "origin".into())])
            .unwrap();
        assert!(overview.version.contains("OpenSSH"), "{}", overview.version);
        let host = &overview.hosts[0];
        assert_eq!(host.remotes, ["origin"]);
        assert!(host.configured);
        assert_eq!(host.keys, ["work_key"]);
        assert!(!host.known);
        assert_eq!(overview.hosts.len(), 1, "the config's host is the remote's");
    }

    #[test]
    fn trusts_the_server_a_config_alias_leads_to() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = Ssh::in_dir(tmp.path());
        std::fs::write(
            tmp.path().join("config"),
            "Host work\n  HostName git.example.invalid\n  Port 2222\n",
        )
        .unwrap();
        let ed = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIazEu89wgQZ4bqs3d63QSMzYVa0MuJ2e2gKTKqu+UUO";
        let work = target("work");
        assert!(ssh.trust(&work, &[format!("work {ed}")]).is_err());
        ssh.trust(&work, &[format!("[git.example.invalid]:2222 {ed}")])
            .unwrap();
        assert!(ssh.host(work, Vec::new(), true, &[]).unwrap().known);
    }

    #[test]
    fn scanned_keys_carry_their_fingerprints_and_a_silent_server_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = Ssh::in_dir(tmp.path());
        // GitHub's published ED25519 key and fingerprint.
        let github = "github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        let keys = ssh.host_keys(vec![github.into()]).unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].line, github);
        assert_eq!(keys[0].kind, "ED25519");
        assert_eq!(
            keys[0].fingerprint,
            "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"
        );
        assert!(ssh.host_keys(vec!["github.com nonsense".into()]).is_err());

        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        let nobody = SshTarget {
            port: Some(port),
            ..target("127.0.0.1")
        };
        let err = ssh.scan(&nobody).unwrap_err().to_string();
        assert!(err.contains("127.0.0.1 showed no host key"), "{err}");
    }

    /// Prints this machine's SSH setup; reads only.
    #[test]
    #[ignore = "reads the real ~/.ssh"]
    fn overview_here() {
        let ssh = Ssh::for_git(&GitCli::new(&crate::git::locate().unwrap())).unwrap();
        let overview = ssh
            .overview(&[(target("bitbucket.org"), "origin".into())])
            .unwrap();
        println!("{overview:#?}");
    }

    #[test]
    fn trusts_only_the_scanned_host() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = Ssh::in_dir(tmp.path());
        let ed = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIazEu89wgQZ4bqs3d63QSMzYVa0MuJ2e2gKTKqu+UUO";
        let line = format!("example.invalid {ed}");
        let example = target("example.invalid");
        assert!(matches!(
            ssh.trust(&example, &[format!("evil.invalid {ed}")]),
            Err(Error::Refused(_))
        ));
        assert!(matches!(
            ssh.trust(&example, &[format!("{line}\nevil.invalid {ed}")]),
            Err(Error::Refused(_))
        ));
        ssh.trust(&example, std::slice::from_ref(&line)).unwrap();
        let other_port = SshTarget {
            port: Some(2222),
            ..example.clone()
        };
        ssh.trust(&other_port, &[format!("[example.invalid]:2222 {ed}")])
            .unwrap();
        let known = std::fs::read_to_string(tmp.path().join("known_hosts")).unwrap();
        assert_eq!(known.lines().count(), 2);
        let host = ssh
            .host(target("example.invalid"), Vec::new(), false, &[])
            .unwrap();
        assert!(host.known);

        // Deduplicates known_hosts lines and promotes shadowed Host above Host *.
        ssh.trust(&example, &[line]).unwrap();
        let known_after = std::fs::read_to_string(tmp.path().join("known_hosts")).unwrap();
        assert_eq!(known_after.lines().count(), 2);

        let shadowed = "Host *\n  IdentitiesOnly no\n\nHost GitHub.com\n  IdentityFile ~/.ssh/old_gh\n  IdentitiesOnly no\n  User git\n";
        let promoted = with_identity(shadowed, "github.com", "~/.ssh/id_gh");
        assert!(
            promoted.find("Host github.com").unwrap() < promoted.find("Host *").unwrap(),
            "{promoted}"
        );
        assert!(!promoted.contains("old_gh"), "{promoted}");
        assert!(promoted.contains("User git"), "{promoted}");
        assert!(same_path(
            Path::new("/c/Users/Max/.ssh/k"),
            Path::new(r"\\?\C:\Users\Max\.ssh\k")
        ));
        assert!(validate_host("-oProxyCommand=bad").is_err());
        let hosts: Vec<_> =
            config_hosts("Host -bad github.com\nHost *.wild !neg\nHost gitlab.com\n").collect();
        assert_eq!(hosts, vec!["github.com", "gitlab.com"]);
    }
}
