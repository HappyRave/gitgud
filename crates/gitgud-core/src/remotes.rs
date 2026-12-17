use std::path::Path;

use serde::Serialize;

use crate::cli::GitCli;
use crate::remote_url::{SshTarget, Transport, ssh_target, swap_protocol, transport, web_url};
use crate::repo::{Error, read_err};

/// Extracts `(target, remote_name)` pairs for every SSH URL and push URL in `remotes`.
#[must_use]
pub fn ssh_targets(remotes: &[RemoteInfo]) -> Vec<(SshTarget, String)> {
    let mut targets = Vec::new();
    for remote in remotes {
        for url in std::iter::once(&remote.url).chain(remote.push_url.as_ref()) {
            if let Some(target) = ssh_target(url) {
                targets.push((target, remote.name.clone()));
            }
        }
    }
    targets
}

/// Where `set_url` keeps the HTTPS URL a remote had before it moved to SSH, so switching back
/// restores it exactly (a user name in it picks the credential manager's account).
const SAVED_HTTPS: &str = "gitgudhttpsurl";

/// A remote as the repository's config sets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteInfo {
    pub name: String,
    pub url: String,
    /// `remote.<name>.pushurl`, when one is set.
    pub push_url: Option<String>,
    pub transport: Transport,
    /// The URL over the other protocol (HTTPS ⇄ SSH), when gitgud can tell it.
    pub swapped: Option<String>,
    /// Its page in a browser, when the URL names one.
    pub web: Option<String>,
}

/// The repository's remotes, in config order.
///
/// # Errors
/// [`Error::Command`] if `git config` fails.
pub fn list(_git: &GitCli, root: &Path) -> Result<Vec<RemoteInfo>, Error> {
    let gix_repo = gix::open(root).map_err(read_err)?;
    let cfg = gix_repo.config_snapshot();
    let mut remotes: Vec<RemoteInfo> = Vec::new();
    let mut saved: Vec<(usize, String)> = Vec::new();
    if let Some(sections) = cfg.sections_by_name("remote") {
        for section in sections {
            let Some(name) = section.header().subsection_name().map(|n| n.to_string()) else {
                continue;
            };
            let at = match remotes.iter().position(|r| r.name == name) {
                Some(at) => at,
                None => {
                    remotes.push(RemoteInfo {
                        name,
                        url: String::new(),
                        push_url: None,
                        transport: Transport::Other,
                        swapped: None,
                        web: None,
                    });
                    remotes.len() - 1
                }
            };
            let remote = &mut remotes[at];
            for value_name in section.value_names() {
                let key: &str = value_name.as_ref();
                let Some(val) = section.value(key) else {
                    continue;
                };
                let value = String::from_utf8_lossy(val.as_ref()).into_owned();
                if key.eq_ignore_ascii_case("url") {
                    remote.url = value;
                    remote.transport = transport(&remote.url);
                    remote.swapped = swap_protocol(&remote.url);
                    remote.web = web_url(&remote.url);
                } else if key.eq_ignore_ascii_case(SAVED_HTTPS) {
                    if let Some(prev) = saved.iter_mut().find(|(idx, _)| *idx == at) {
                        prev.1 = value;
                    } else {
                        saved.push((at, value));
                    }
                } else if key.eq_ignore_ascii_case("pushurl") {
                    remote.push_url = Some(value);
                }
            }
        }
    }
    for (at, https) in saved {
        let remote = &mut remotes[at];
        if remote.transport == Transport::Ssh
            && swap_protocol(&https).as_deref() == Some(remote.url.as_str())
        {
            remote.swapped = Some(https);
        }
    }
    Ok(remotes)
}

/// Sets remote `name`'s fetch URL, or its push URL with `push` (an empty one removes it).
///
/// # Errors
/// [`Error::Refused`] for an empty fetch URL, else git's error.
pub fn set_url(git: &GitCli, root: &Path, name: &str, url: &str, push: bool) -> Result<(), Error> {
    let name = crate::branches::reject_option_like(name, "remote")?;
    let url = url.trim();
    if push && url.is_empty() {
        let key = format!("remote.{name}.pushurl");
        return crate::config::unset_config_key(git, root, None, &key);
    }
    if url.is_empty() {
        return Err(Error::Refused("A remote needs a URL.".into()));
    }
    if push {
        let key = format!("remote.{name}.pushurl");
        git.run(root, &["config", "--", &key, url], None).map(drop)
    } else {
        let key = format!("remote.{name}.url");
        let old = gix::open(root)
            .ok()
            .and_then(|r| {
                r.config_snapshot()
                    .string(&key)
                    .map(|s| s.to_string().trim().to_owned())
            })
            .unwrap_or_default();
        if transport(&old) == Transport::Https && transport(url) == Transport::Ssh {
            let saved_key = format!("remote.{name}.{SAVED_HTTPS}");
            git.run(root, &["config", "--", &saved_key, &old], None)?;
        }
        git.run(root, &["remote", "set-url", "--", name, url], None)
            .map(drop)
    }
}

/// Adds remote `name` at `url`, without fetching it.
///
/// # Errors
/// [`Error::Refused`] for an empty name or URL, else git's error (a name already taken).
pub fn add(git: &GitCli, root: &Path, name: &str, url: &str) -> Result<(), Error> {
    let name = crate::branches::reject_option_like(name, "remote")?;
    let url = url.trim();
    if url.is_empty() {
        return Err(Error::Refused("A remote needs a name and a URL.".into()));
    }
    git.run(root, &["remote", "add", "--", name, url], None)
        .map(drop)
}

/// Renames remote `from` to `to`, with its remote-tracking branches and upstreams.
///
/// # Errors
/// [`Error::Refused`] for an empty name, else git's error.
pub fn rename(git: &GitCli, root: &Path, from: &str, to: &str) -> Result<(), Error> {
    let from = crate::branches::reject_option_like(from, "remote")?;
    let to = crate::branches::reject_option_like(to, "remote")?;
    git.run(root, &["remote", "rename", "--", from, to], None)
        .map(drop)
}

/// Removes remote `name`, its remote-tracking branches and the upstreams pointing at it.
///
/// # Errors
/// git's error.
pub fn remove(git: &GitCli, root: &Path, name: &str) -> Result<(), Error> {
    let name = crate::branches::reject_option_like(name, "remote")?;
    git.run(root, &["remote", "remove", "--", name], None)
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git;
    use crate::testing::TestRepo;

    #[test]
    fn edits_remotes_like_the_cli() {
        let repo = TestRepo::init();
        let cli = GitCli::new(&git::locate().unwrap());
        let root = repo.path();
        assert!(list(&cli, root).unwrap().is_empty());

        add(&cli, root, "origin", "https://github.com/Max/boat.git").unwrap();
        add(
            &cli,
            root,
            "team.mirror",
            "git@bitbucket.org:studio/boat.git",
        )
        .unwrap();
        let remotes = list(&cli, root).unwrap();
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[0].transport, Transport::Https);
        assert_eq!(
            remotes[0].swapped.as_deref(),
            Some("git@github.com:Max/boat.git")
        );
        assert_eq!(
            remotes[0].web.as_deref(),
            Some("https://github.com/Max/boat")
        );
        assert_eq!(remotes[1].name, "team.mirror", "a dot in the name survives");
        assert_eq!(remotes[1].transport, Transport::Ssh);

        set_url(&cli, root, "origin", "git@github.com:Max/boat.git", false).unwrap();
        set_url(&cli, root, "origin", "git@github.com:Max/push.git", true).unwrap();
        let origin = &list(&cli, root).unwrap()[0];
        assert_eq!(origin.url, "git@github.com:Max/boat.git");
        assert_eq!(
            origin.push_url.as_deref(),
            Some("git@github.com:Max/push.git")
        );
        assert_eq!(
            repo.git(&["remote", "get-url", "--push", "origin"]).trim(),
            "git@github.com:Max/push.git"
        );
        set_url(&cli, root, "origin", "", true).unwrap();
        set_url(&cli, root, "origin", "", true).unwrap();
        assert_eq!(list(&cli, root).unwrap()[0].push_url, None);
        assert!(matches!(
            set_url(&cli, root, "origin", " ", false),
            Err(Error::Refused(_))
        ));

        rename(&cli, root, "team.mirror", "mirror").unwrap();
        assert!(add(&cli, root, "mirror", "x").is_err(), "taken");
        remove(&cli, root, "origin").unwrap();
        let names: Vec<_> = list(&cli, root)
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, ["mirror"]);
        assert!(remove(&cli, root, "origin").is_err());
    }

    #[test]
    fn switching_back_to_https_keeps_the_user_name() {
        let repo = TestRepo::init();
        let cli = GitCli::new(&git::locate().unwrap());
        let root = repo.path();
        let https = "https://max@bitbucket.org/studio/arcade.git";
        add(&cli, root, "origin", https).unwrap();

        let ssh = list(&cli, root).unwrap()[0].swapped.clone().unwrap();
        assert_eq!(ssh, "git@bitbucket.org:studio/arcade.git");
        set_url(&cli, root, "origin", &ssh, false).unwrap();
        let back = list(&cli, root).unwrap()[0].swapped.clone().unwrap();
        assert_eq!(back, https, "the saved HTTPS URL, user name and all");

        set_url(&cli, root, "origin", &back, false).unwrap();
        rename(&cli, root, "origin", "upstream").unwrap();
        set_url(&cli, root, "upstream", &ssh, false).unwrap();
        assert_eq!(
            list(&cli, root).unwrap()[0].swapped.as_deref(),
            Some(https),
            "the saved URL follows a rename"
        );

        set_url(
            &cli,
            root,
            "upstream",
            "git@bitbucket.org:studio/other.git",
            false,
        )
        .unwrap();
        assert_eq!(
            list(&cli, root).unwrap()[0].swapped.as_deref(),
            Some("https://bitbucket.org/studio/other.git"),
            "a saved URL for another repository is ignored"
        );
    }
}
