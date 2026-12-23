use gix::remote::Direction;
use serde::{Deserialize, Serialize};

use crate::repo::{Error, Repo, read_err};

/// Hosting provider inferred from a remote URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum HostKind {
    GitHub,
    Bitbucket,
    GitLab,
    AzureDevOps,
    Codeberg,
    Other,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedRemote {
    host_kind: HostKind,
    repo_path: String,
}

/// Detects the hosting provider of a git remote URL.
#[must_use]
pub fn detect_host(url: &str) -> HostKind {
    parse_remote(url).map_or(HostKind::None, |r| r.host_kind)
}

/// Builds the browser URL to open or create a pull request for `branch` on `url`,
/// supporting GitHub and Bitbucket Cloud.
#[must_use]
pub fn pr_url_for(url: &str, branch: &str) -> Option<String> {
    pr_url_for_base(url, branch, None)
}

/// Builds the browser URL to open or create a pull request for `branch` targeting
/// `base` (when given) on `url`.
#[must_use]
pub fn pr_url_for_base(url: &str, branch: &str, base: Option<&str>) -> Option<String> {
    let parsed = parse_remote(url)?;
    if parsed.repo_path.is_empty() || branch.trim().is_empty() {
        return None;
    }
    let clean_base = base.map(str::trim).filter(|b| !b.is_empty());
    match parsed.host_kind {
        HostKind::GitHub => {
            let encoded_branch = encode_branch_path(branch);
            if let Some(target) = clean_base {
                let encoded_base = encode_branch_path(target);
                Some(format!(
                    "https://github.com/{}/compare/{encoded_base}...{encoded_branch}?expand=1",
                    parsed.repo_path
                ))
            } else {
                Some(format!(
                    "https://github.com/{}/pull/new/{encoded_branch}",
                    parsed.repo_path
                ))
            }
        }
        HostKind::Bitbucket => {
            let mut pr = format!(
                "https://bitbucket.org/{}/pull-requests/new?source={}",
                parsed.repo_path,
                percent_encode(branch)
            );
            if let Some(target) = clean_base {
                pr.push_str("&dest=");
                pr.push_str(&percent_encode(target));
            }
            pr.push_str("&t=1");
            Some(pr)
        }
        HostKind::GitLab
        | HostKind::AzureDevOps
        | HostKind::Codeberg
        | HostKind::Other
        | HostKind::None => None,
    }
}

fn encode_branch_path(branch: &str) -> String {
    branch
        .split('/')
        .map(percent_encode)
        .collect::<Vec<_>>()
        .join("/")
}

impl Repo {
    /// Host of the repository's primary remote (`origin`, else the first configured remote).
    #[must_use]
    pub fn primary_host(&self) -> HostKind {
        self.primary_remote_url()
            .map_or(HostKind::None, |u| detect_host(&u))
    }

    /// Pull request creation URL for `branch` on its remote (or `origin` / first remote).
    ///
    /// # Errors
    /// [`Error::Read`] when git config can't be read.
    pub fn pr_url(&self, branch: &str) -> Result<Option<String>, Error> {
        self.pr_url_with_base(branch, None)
    }

    /// Pull request creation URL for `branch` targeting optional `base` branch.
    ///
    /// # Errors
    /// [`Error::Read`] when git config can't be read.
    pub fn pr_url_with_base(
        &self,
        branch: &str,
        base: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let repo = self.gix();
        let remote_name = repo
            .try_find_reference(&format!("refs/heads/{branch}"))
            .map_err(read_err)?
            .and_then(|r| {
                repo.branch_remote_name(r.name().shorten(), Direction::Push)
                    .or_else(|| repo.branch_remote_name(r.name().shorten(), Direction::Fetch))
            })
            .map(|n| n.as_bstr().to_string());
        let url = match remote_name {
            Some(name) => self.remote_url(&name),
            None => self.primary_remote_url(),
        };
        Ok(url.and_then(|u| pr_url_for_base(&u, branch, base)))
    }

    pub fn remote_url(&self, name: &str) -> Option<String> {
        let repo = self.gix();
        let remote = repo.find_remote(name).ok()?;
        remote
            .url(Direction::Push)
            .or_else(|| remote.url(Direction::Fetch))
            .map(|u| u.to_bstring().to_string())
    }

    pub fn primary_remote_url(&self) -> Option<String> {
        self.remote_url(&self.primary_remote()?)
    }

    /// `origin`, else the first remote by name.
    pub fn primary_remote(&self) -> Option<String> {
        let names: Vec<String> = self
            .gix()
            .remote_names()
            .into_iter()
            .map(|n| n.to_string())
            .collect();
        if names.iter().any(|n| n == "origin") {
            Some("origin".to_owned())
        } else {
            names.into_iter().min()
        }
    }
}

fn parse_remote(url: &str) -> Option<ParsedRemote> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let (host, raw_path) = if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
        .or_else(|| url.strip_prefix("git://"))
    {
        let (authority, path) = rest.split_once('/')?;
        let host_port = authority
            .rsplit_once('@')
            .map_or(authority, |(_, after)| after);
        let host = host_port.split(':').next()?;
        (host, path)
    } else if let Some((left, path)) = scp_parts(url) {
        let host = left.rsplit_once('@').map_or(left, |(_, h)| h);
        (host, path)
    } else {
        return None;
    };

    let host_lower = web_host(host);
    let host_kind = if host_lower == "github.com" {
        HostKind::GitHub
    } else if host_lower == "bitbucket.org" {
        HostKind::Bitbucket
    } else if host_lower == "gitlab.com" {
        HostKind::GitLab
    } else if host_lower == "dev.azure.com"
        || host_lower == "ssh.dev.azure.com"
        || host_lower.ends_with(".visualstudio.com")
    {
        HostKind::AzureDevOps
    } else if host_lower == "codeberg.org" {
        HostKind::Codeberg
    } else if !host_lower.is_empty() {
        HostKind::Other
    } else {
        HostKind::None
    };

    let trimmed = raw_path.trim_matches('/');
    let repo_path = trimmed.strip_suffix(".git").unwrap_or(trimmed).to_owned();
    Some(ParsedRemote {
        host_kind,
        repo_path,
    })
}

/// The lowercased host `host` stands for: GitHub and Bitbucket serve SSH on port 443 under
/// other names.
fn web_host(host: &str) -> String {
    match host.to_ascii_lowercase().as_str() {
        "ssh.bitbucket.org" | "altssh.bitbucket.org" => "bitbucket.org".to_owned(),
        "ssh.github.com" => "github.com".to_owned(),
        other => other.to_owned(),
    }
}

/// How a remote URL reaches its server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Transport {
    Https,
    Ssh,
    Other,
}

/// Where an SSH remote URL connects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SshTarget {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
}

/// How `url` reaches its server.
#[must_use]
pub fn transport(url: &str) -> Transport {
    let url = url.trim();
    if url.starts_with("https://") || url.starts_with("http://") {
        Transport::Https
    } else if ssh_target(url).is_some() {
        Transport::Ssh
    } else {
        Transport::Other
    }
}

/// The user, host and port an SSH remote URL (`ssh://…` or `user@host:path`) connects to.
#[must_use]
pub fn ssh_target(url: &str) -> Option<SshTarget> {
    let (authority, port) = if let Some(rest) = url.trim().strip_prefix("ssh://") {
        let authority = rest.split('/').next()?;
        match authority.rsplit_once(':') {
            Some((a, p)) => (a, Some(p.parse().ok()?)),
            None => (authority, None),
        }
    } else {
        (scp_parts(url.trim())?.0, None)
    };
    let (user, host) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_owned()), h),
        None => (None, authority),
    };
    (!host.is_empty()).then(|| SshTarget {
        user,
        host: host.to_owned(),
        port,
    })
}

/// `[user@]host` and the path of an SCP-style URL; `None` for anything else, Windows drive
/// paths included.
fn scp_parts(url: &str) -> Option<(&str, &str)> {
    if url.contains("://") || url.contains('\\') {
        return None;
    }
    let (left, path) = url.split_once(':')?;
    if left.is_empty()
        || left.contains('/')
        || (left.len() == 1 && left.as_bytes()[0].is_ascii_alphabetic())
    {
        return None;
    }
    Some((left, path))
}

/// The same repository over the other protocol: an HTTPS URL as SSH, an SSH URL as HTTPS.
/// `None` when the URL isn't one of those, or names a port the other protocol can't keep.
#[must_use]
pub fn swap_protocol(url: &str) -> Option<String> {
    let url = url.trim();
    if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    {
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        if host.contains(':') || path.is_empty() {
            return None;
        }
        if host.eq_ignore_ascii_case("dev.azure.com") {
            let (org_proj, repo) = path.split_once("/_git/")?;
            return Some(format!("git@ssh.dev.azure.com:v3/{org_proj}/{repo}"));
        }
        return Some(format!("git@{host}:{path}"));
    }
    let target = ssh_target(url)?;
    let path = if let Some(rest) = url.strip_prefix("ssh://") {
        rest.split_once('/')?.1
    } else {
        scp_parts(url)?.1
    };
    let path = path.trim_start_matches('/');
    if target.host.eq_ignore_ascii_case("ssh.dev.azure.com") {
        let rest = path.strip_prefix("v3/")?;
        let (org_proj, repo) = rest.rsplit_once('/')?;
        return Some(format!("https://dev.azure.com/{org_proj}/_git/{repo}"));
    }
    (!path.is_empty()).then(|| format!("https://{}/{path}", web_host(&target.host)))
}

/// The repository's page in a browser, `None` for a URL that isn't HTTPS or SSH.
#[must_use]
pub fn web_url(url: &str) -> Option<String> {
    let url = url.trim();
    let https = if transport(url) == Transport::Https {
        url.to_owned()
    } else {
        swap_protocol(url)?
    };
    let (scheme, rest) = https.split_once("://")?;
    let (authority, path) = rest.split_once('/')?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    (!path.is_empty()).then(|| format!("{scheme}://{host}/{path}"))
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_has_a_web_page_over_either_protocol() {
        for (url, page) in [
            (
                "https://max@bitbucket.org/vex/boat.git",
                Some("https://bitbucket.org/vex/boat"),
            ),
            (
                "git@github.com:Max/boat.git",
                Some("https://github.com/Max/boat"),
            ),
            (
                "git@ssh.dev.azure.com:v3/org/proj/boat",
                Some("https://dev.azure.com/org/proj/_git/boat"),
            ),
            (
                "http://git.local:3000/boat",
                Some("http://git.local:3000/boat"),
            ),
            ("C:/remotes/boat.git", None),
            ("", None),
        ] {
            assert_eq!(web_url(url).as_deref(), page, "{url}");
        }
    }

    #[test]
    fn detects_github_and_bitbucket_urls() {
        for url in [
            "https://github.com/Max/boat.git",
            "git@github.com:Max/boat.git",
            "ssh://git@github.com/Max/boat",
            "https://user@github.com/Max/boat",
            "ssh://git@ssh.github.com:443/Max/boat.git",
        ] {
            assert_eq!(detect_host(url), HostKind::GitHub, "{url}");
            assert_eq!(
                pr_url_for(url, "feature/login"),
                Some("https://github.com/Max/boat/pull/new/feature/login".into())
            );
        }

        for url in [
            "https://max@bitbucket.org/studio/arcade.git",
            "git@bitbucket.org:studio/arcade.git",
            "ssh://git@bitbucket.org:22/studio/arcade.git",
            "ssh://git@altssh.bitbucket.org:443/studio/arcade.git",
        ] {
            assert_eq!(detect_host(url), HostKind::Bitbucket, "{url}");
            assert_eq!(
                pr_url_for(url, "feature/login"),
                Some(
                    "https://bitbucket.org/studio/arcade/pull-requests/new?source=feature%2Flogin&t=1"
                        .into()
                )
            );
        }

        for (url, kind) in [
            ("https://gitlab.com/a/b.git", HostKind::GitLab),
            ("git@gitlab.com:a/b.git", HostKind::GitLab),
            (
                "https://max@dev.azure.com/org/proj/_git/repo",
                HostKind::AzureDevOps,
            ),
            (
                "git@ssh.dev.azure.com:v3/org/proj/repo",
                HostKind::AzureDevOps,
            ),
            (
                "https://org.visualstudio.com/proj/_git/repo",
                HostKind::AzureDevOps,
            ),
            ("https://codeberg.org/a/b.git", HostKind::Codeberg),
            ("https://git.studio.local/a/b.git", HostKind::Other),
        ] {
            assert_eq!(detect_host(url), kind, "{url}");
            assert_eq!(pr_url_for(url, "main"), None, "{url}");
        }
        assert_eq!(detect_host("C:/repos/bare.git"), HostKind::None);
        assert_eq!(detect_host("C:\\repos\\bare.git"), HostKind::None);
    }

    #[test]
    fn swaps_between_https_and_ssh() {
        for (https, ssh) in [
            (
                "https://github.com/Max/boat.git",
                "git@github.com:Max/boat.git",
            ),
            ("https://gitlab.com/a/b", "git@gitlab.com:a/b"),
            (
                "https://dev.azure.com/org/proj/_git/repo",
                "git@ssh.dev.azure.com:v3/org/proj/repo",
            ),
        ] {
            assert_eq!(swap_protocol(https).as_deref(), Some(ssh), "{https}");
            assert_eq!(swap_protocol(ssh).as_deref(), Some(https), "{ssh}");
        }
        assert_eq!(
            swap_protocol("https://max@bitbucket.org/studio/arcade.git").as_deref(),
            Some("git@bitbucket.org:studio/arcade.git")
        );
        assert_eq!(
            swap_protocol("ssh://git@bitbucket.org:22/studio/arcade.git").as_deref(),
            Some("https://bitbucket.org/studio/arcade.git")
        );
        for alias in [
            "git@ssh.bitbucket.org:studio/arcade.git",
            "ssh://git@altssh.bitbucket.org:443/studio/arcade.git",
        ] {
            assert_eq!(
                swap_protocol(alias).as_deref(),
                Some("https://bitbucket.org/studio/arcade.git"),
                "{alias}"
            );
        }
        assert_eq!(
            swap_protocol("ssh://git@ssh.github.com:443/Max/boat.git").as_deref(),
            Some("https://github.com/Max/boat.git")
        );
        for none in [
            "https://git.studio.local:8443/a/b.git",
            "C:/repos/bare.git",
            "C:\\repos\\bare.git",
            "file:///c/repos/bare.git",
            "https://github.com/",
        ] {
            assert_eq!(swap_protocol(none), None, "{none}");
        }
    }

    #[test]
    fn reads_ssh_targets_and_transports() {
        assert_eq!(
            ssh_target("git@bitbucket.org:studio/arcade.git"),
            Some(SshTarget {
                user: Some("git".into()),
                host: "bitbucket.org".into(),
                port: None
            })
        );
        assert_eq!(
            ssh_target("ssh://git@host.local:2222/a/b.git"),
            Some(SshTarget {
                user: Some("git".into()),
                host: "host.local".into(),
                port: Some(2222)
            })
        );
        assert_eq!(
            ssh_target("ssh://host.local/a"),
            Some(SshTarget {
                user: None,
                host: "host.local".into(),
                port: None
            })
        );
        assert_eq!(ssh_target("https://github.com/a/b"), None);
        assert_eq!(ssh_target("D:/repos/x"), None);
        assert_eq!(transport("https://github.com/a/b"), Transport::Https);
        assert_eq!(transport("git@github.com:a/b"), Transport::Ssh);
        assert_eq!(transport("C:/repos/x"), Transport::Other);
    }

    #[test]
    fn encodes_branch_names_safely() {
        assert_eq!(
            pr_url_for("https://github.com/o/r.git", "fix/bug #1"),
            Some("https://github.com/o/r/pull/new/fix/bug%20%231".into())
        );
    }

    #[test]
    fn builds_stacked_pr_urls_with_base() {
        assert_eq!(
            pr_url_for_base(
                "https://github.com/Max/boat.git",
                "stack/part2",
                Some("stack/part1")
            ),
            Some("https://github.com/Max/boat/compare/stack/part1...stack/part2?expand=1".into())
        );
        assert_eq!(
            pr_url_for_base(
                "git@bitbucket.org:studio/arcade.git",
                "stack/part2",
                Some("stack/part1")
            ),
            Some(
                "https://bitbucket.org/studio/arcade/pull-requests/new?source=stack%2Fpart2&dest=stack%2Fpart1&t=1"
                    .into()
            )
        );
    }

    #[test]
    fn parses_urls_with_at_in_path_and_slash_in_scp_left() {
        assert_eq!(
            parse_remote("https://github.com/org/@scope/repo.git"),
            Some(ParsedRemote {
                host_kind: HostKind::GitHub,
                repo_path: "org/@scope/repo".into(),
            })
        );
        assert_eq!(scp_parts("dir/sub:file"), None);
        assert_eq!(transport("dir/sub:file"), Transport::Other);
    }
}
