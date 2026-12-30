use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cli::{GitCli, command_error, failure_message, non_interactive};
use crate::repo::Error;

/// More would be thousands of repos nobody scrolls through.
const MAX_PAGES: usize = 20;
/// Bitbucket workspaces listed at the same time, at most.
const WORKSPACES_AT_ONCE: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Host {
    Github,
    Bitbucket,
}

impl Host {
    /// The host git's credential helper keys the login by.
    #[must_use]
    pub fn domain(self) -> &'static str {
        match self {
            Self::Github => "github.com",
            Self::Bitbucket => "bitbucket.org",
        }
    }

    fn api(self) -> &'static str {
        match self {
            Self::Github => "https://api.github.com",
            Self::Bitbucket => "https://api.bitbucket.org/2.0",
        }
    }
}

/// Which login to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Login {
    /// Only one the helper already has; never asks.
    Saved,
    /// The saved one, else the helper's sign-in window.
    Ask,
    /// Forget the saved one (the host refused it), then sign in.
    Replace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Listed,
    /// No saved login for the host.
    SignedOut,
    /// The host turned the saved login down (expired or revoked).
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteRepo {
    /// `owner/name` (`workspace/slug` on Bitbucket).
    pub full_name: String,
    pub https_url: String,
    pub ssh_url: String,
    pub description: String,
    pub private: bool,
    /// Last push or update, ISO 8601 UTC.
    pub updated: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HostRepos {
    pub host: Host,
    pub access: Access,
    pub account: Option<String>,
    /// Most recently updated first.
    pub repos: Vec<RemoteRepo>,
}

/// Lists the repositories the `host` login can reach, with the login git's
/// credential helper (GCM) keeps for that host.
///
/// # Errors
/// [`Error::Command`] when an asked-for sign-in fails or is cancelled;
/// [`Error::Read`] when the host can't be reached or answers oddly.
pub fn list_repos(git: &GitCli, host: Host, login: Login) -> Result<HostRepos, Error> {
    let (dir, ceiling) = crate::cli::no_repo_dir();
    list_from(git, &dir, Some(&ceiling), host.api(), host, login)
}

/// [`list_repos`] at `api`, with the credential helper git has in `cwd`.
fn list_from(
    git: &GitCli,
    cwd: &Path,
    ceiling: Option<&Path>,
    api: &str,
    host: Host,
    login: Login,
) -> Result<HostRepos, Error> {
    let ask = format!("protocol=https\nhost={}\n\n", host.domain());
    if login == Login::Replace {
        credential(git, cwd, ceiling, "reject", &ask, false)?;
    }
    let out = match credential(git, cwd, ceiling, "fill", &ask, login != Login::Saved) {
        Ok(out) => out,
        Err(_) if login == Login::Saved => return Ok(HostRepos::empty(host, Access::SignedOut)),
        Err(e) => return Err(e),
    };
    let cred = Credential::parse(&out);
    let (Some(user), Some(token)) = (cred.get("username"), cred.get("password")) else {
        return Ok(HostRepos::empty(host, Access::SignedOut));
    };
    let repos = match host {
        Host::Github => github(api, token)?,
        Host::Bitbucket => bitbucket(api, user, token)?,
    };
    let Some(mut repos) = repos else {
        return Ok(HostRepos {
            account: Some(user.to_owned()),
            ..HostRepos::empty(host, Access::Refused)
        });
    };
    // As git does after a login worked: a new sign-in gets stored.
    credential(git, cwd, ceiling, "approve", &out, false)?;
    repos.sort_by(|a, b| b.updated.cmp(&a.updated));
    Ok(HostRepos {
        host,
        access: Access::Listed,
        account: Some(user.to_owned()),
        repos,
    })
}

impl HostRepos {
    fn empty(host: Host, access: Access) -> Self {
        Self {
            host,
            access,
            account: None,
            repos: Vec::new(),
        }
    }
}

/// `git credential <op>` fed `input`; the helper may show its sign-in window
/// only when `interactive`.
fn credential(
    git: &GitCli,
    cwd: &Path,
    ceiling: Option<&Path>,
    op: &str,
    input: &str,
    interactive: bool,
) -> Result<String, Error> {
    let args = ["credential", op];
    let fail = |message: String| command_error(&args, message);
    let mut cmd = git.command(cwd, &args);
    if let Some(ceiling) = ceiling {
        cmd.env("GIT_CEILING_DIRECTORIES", ceiling);
    }
    cmd.stdin(Stdio::piped());
    if !interactive {
        non_interactive(&mut cmd, cwd);
    }
    let mut child = cmd.spawn().map_err(|e| fail(e.to_string()))?;
    if let Some(mut pipe) = child.stdin.take() {
        pipe.write_all(input.as_bytes())
            .map_err(|e| fail(e.to_string()))?;
    }
    let output = child.wait_with_output().map_err(|e| fail(e.to_string()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(stdout);
    }
    Err(fail(failure_message(
        "",
        &String::from_utf8_lossy(&output.stderr),
    )))
}

/// `key=value` lines of git's credential protocol.
struct Credential(Vec<(String, String)>);

impl Credential {
    fn parse(text: &str) -> Self {
        Self(
            text.lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        )
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, v)| k == key && !v.is_empty())
            .map(|(_, v)| v.as_str())
    }
}

fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent("gitgud")
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

/// A JSON page and the next page's URL from a `Link` header; `None` when the
/// login is turned down.
fn get_json(
    agent: &ureq::Agent,
    url: &str,
    auth: &str,
) -> Result<Option<(Value, Option<String>)>, Error> {
    let fail = |e: &dyn std::fmt::Display| Error::Read(format!("{url}: {e}"));
    let mut resp = agent
        .get(url)
        .header("Authorization", auth)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| fail(&e))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Ok(None);
    }
    let body = resp.body_mut().read_to_string().map_err(|e| fail(&e))?;
    if status != 200 {
        return Err(fail(&format!("HTTP {status} {}", body.trim())));
    }
    let next = resp
        .headers()
        .get("link")
        .and_then(|v| v.to_str().ok())
        .and_then(next_link);
    let json = serde_json::from_str(&body).map_err(|e| fail(&e))?;
    Ok(Some((json, next)))
}

fn split_origin(url: &str) -> Result<(&str, &str), Error> {
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(Error::Read(format!("invalid pagination URL: {url}")));
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(Error::Read(format!(
            "pagination URL must be absolute: {url}"
        )));
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() || authority.contains('@') {
        return Err(Error::Read(format!(
            "invalid host in pagination URL: {url}"
        )));
    }
    Ok((scheme, authority))
}

fn validate_pagination_url(base_api: &str, candidate: &str) -> Result<(), Error> {
    let (base_scheme, base_auth) = split_origin(base_api)?;
    let (cand_scheme, cand_auth) = split_origin(candidate)?;
    if base_scheme.eq_ignore_ascii_case("https") && !cand_scheme.eq_ignore_ascii_case("https") {
        return Err(Error::Read(format!(
            "refusing non-HTTPS pagination URL: {candidate}"
        )));
    }
    if !cand_scheme.eq_ignore_ascii_case(base_scheme) || !cand_auth.eq_ignore_ascii_case(base_auth)
    {
        return Err(Error::Read(format!(
            "refusing cross-origin pagination URL: {candidate}"
        )));
    }
    Ok(())
}

/// The `rel="next"` URL of a GitHub RFC 8288 `Link` header.
fn next_link(header: &str) -> Option<String> {
    header.split('<').skip(1).find_map(|link| {
        let (url, params) = link.split_once('>')?;
        params
            .split([';', ','])
            .any(|p| p.trim().replace('"', "").eq_ignore_ascii_case("rel=next"))
            .then(|| url.to_owned())
    })
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn github(api: &str, token: &str) -> Result<Option<Vec<RemoteRepo>>, Error> {
    let agent = agent();
    let auth = format!("Bearer {token}");
    let mut url = Some(format!(
        "{api}/user/repos?per_page=100&affiliation=owner,collaborator,organization_member"
    ));
    let mut repos = Vec::new();
    for _ in 0..MAX_PAGES {
        let Some(page) = url.take() else { break };
        validate_pagination_url(api, &page)?;
        let Some((json, next)) = get_json(&agent, &page, &auth)? else {
            return Ok(None);
        };
        repos.extend(json.as_array().into_iter().flatten().map(|r| {
            RemoteRepo {
                full_name: text(r, "full_name"),
                https_url: text(r, "clone_url"),
                ssh_url: text(r, "ssh_url"),
                description: text(r, "description"),
                private: r["private"].as_bool().unwrap_or(false),
                updated: r["pushed_at"]
                    .as_str()
                    .or_else(|| r["updated_at"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
            }
        }));
        url = next;
    }
    Ok(Some(repos))
}

/// Bitbucket lists repos per workspace. GCM keeps an OAuth token (Bearer);
/// an app password or API token goes as Basic.
fn bitbucket(api: &str, user: &str, token: &str) -> Result<Option<Vec<RemoteRepo>>, Error> {
    use base64::Engine;
    let agent = agent();
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{token}"));
    let mut auth = format!("Bearer {token}");
    let mut slugs: Vec<String> = Vec::new();
    let mut next_url = Some(format!("{api}/user/workspaces?pagelen=100"));
    let mut authed = false;
    for _ in 0..MAX_PAGES {
        let Some(page_url) = next_url.take() else {
            break;
        };
        validate_pagination_url(api, &page_url)?;
        let (json, _) = if !authed {
            match get_json(&agent, &page_url, &auth)? {
                Some(page) => {
                    authed = true;
                    page
                }
                None => {
                    auth = format!("Basic {basic}");
                    let Some(page) = get_json(&agent, &page_url, &auth)? else {
                        return Ok(None);
                    };
                    authed = true;
                    page
                }
            }
        } else {
            let Some(page) = get_json(&agent, &page_url, &auth)? else {
                return Ok(None);
            };
            page
        };
        slugs.extend(
            json["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| w["workspace"]["slug"].as_str().map(str::to_owned)),
        );
        next_url = json["next"].as_str().map(str::to_owned);
    }

    let repos = crate::sync::map_bounded(&slugs, WORKSPACES_AT_ONCE, |slug| {
        fetch_bitbucket_workspace(&agent, api, &auth, slug)
    })
    .into_iter()
    .collect::<Result<Option<Vec<_>>, _>>()?;
    Ok(repos.map(|r| r.into_iter().flatten().collect()))
}

fn fetch_bitbucket_workspace(
    agent: &ureq::Agent,
    api: &str,
    auth: &str,
    slug: &str,
) -> Result<Option<Vec<RemoteRepo>>, Error> {
    let mut repos = Vec::new();
    let mut url = Some(format!(
        "{api}/repositories/{slug}?role=member&pagelen=100&fields=next,values.full_name,\
         values.links.clone,values.description,values.is_private,values.updated_on"
    ));
    for _ in 0..MAX_PAGES {
        let Some(page) = url.take() else { break };
        validate_pagination_url(api, &page)?;
        let Some((json, _)) = get_json(agent, &page, auth)? else {
            return Ok(None);
        };
        repos.extend(json["values"].as_array().into_iter().flatten().map(|r| {
            let clone = |name: &str| {
                r["links"]["clone"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|l| l["name"] == name)
                    .map(|l| text(l, "href"))
                    .unwrap_or_default()
            };
            RemoteRepo {
                full_name: text(r, "full_name"),
                https_url: clone("https"),
                ssh_url: clone("ssh"),
                description: text(r, "description"),
                private: r["is_private"].as_bool().unwrap_or(false),
                updated: text(r, "updated_on"),
            }
        }));
        url = json["next"].as_str().map(str::to_owned);
    }
    Ok(Some(repos))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    type Handler = dyn Fn(&str, &str) -> (u16, String, Option<String>) + Send + Sync;

    /// A local HTTP server answering `handler(path, authorization)`; returns its
    /// base URL and the paths asked for.
    fn serve(handler: Box<Handler>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
                let mut auth = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':')
                        && k.eq_ignore_ascii_case("authorization")
                    {
                        auth = v.trim().to_owned();
                    }
                }
                log.lock().unwrap().push(path.clone());
                let (status, body, link) = handler(&path, &auth);
                let link = link.map(|l| format!("Link: {l}\r\n")).unwrap_or_default();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{link}\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (base, seen)
    }

    #[test]
    fn reads_the_next_link_and_credential_lines() {
        let header = r#"<https://api.github.com/user/repos?affiliation=owner,collaborator&page=2>; rel="next", <https://api.github.com/user/repos?page=5>; rel="last""#;
        assert_eq!(
            next_link(header).as_deref(),
            Some("https://api.github.com/user/repos?affiliation=owner,collaborator&page=2")
        );
        assert_eq!(next_link(r#"<x>; rel="prev""#), None);
        assert!(
            validate_pagination_url(
                "https://api.github.com",
                "https://evil.example.com/user/repos"
            )
            .is_err()
        );
        assert!(
            validate_pagination_url("https://api.github.com", "http://api.github.com/user/repos")
                .is_err()
        );

        let cred =
            Credential::parse("protocol=https\nhost=github.com\nusername=me\npassword=a=b\n");
        assert_eq!(cred.get("username"), Some("me"));
        assert_eq!(cred.get("password"), Some("a=b"));
        assert_eq!(Credential::parse("username=\n").get("username"), None);
    }

    #[test]
    fn github_follows_pages_and_reports_a_refused_login() {
        let base = Arc::new(Mutex::new(String::new()));
        let link_base = base.clone();
        let (url, seen) = serve(Box::new(move |path, auth| {
            assert_eq!(auth, "Bearer tok");
            if path.contains("page=2") {
                let body = r#"[{"full_name":"org/b","clone_url":"https://github.com/org/b.git","ssh_url":"git@github.com:org/b.git","private":true,"pushed_at":null,"updated_at":"2026-01-01T00:00:00Z","description":null}]"#;
                return (200, body.into(), None);
            }
            let next = format!(
                "<{}/user/repos?page=2>; rel=\"next\"",
                link_base.lock().unwrap()
            );
            let body = r#"[{"full_name":"me/a","clone_url":"https://github.com/me/a.git","ssh_url":"git@github.com:me/a.git","private":false,"pushed_at":"2026-02-01T00:00:00Z","description":"A"}]"#;
            (200, body.into(), Some(next))
        }));
        *base.lock().unwrap() = url.clone();

        let repos = github(&url, "tok").unwrap().unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert_eq!(
            repos,
            [
                RemoteRepo {
                    full_name: "me/a".into(),
                    https_url: "https://github.com/me/a.git".into(),
                    ssh_url: "git@github.com:me/a.git".into(),
                    description: "A".into(),
                    private: false,
                    updated: "2026-02-01T00:00:00Z".into(),
                },
                RemoteRepo {
                    full_name: "org/b".into(),
                    https_url: "https://github.com/org/b.git".into(),
                    ssh_url: "git@github.com:org/b.git".into(),
                    description: String::new(),
                    private: true,
                    updated: "2026-01-01T00:00:00Z".into(),
                },
            ]
        );

        let (refusing, _) = serve(Box::new(|_, _| (401, "{}".into(), None)));
        assert_eq!(github(&refusing, "tok").unwrap(), None);
        let (broken, _) = serve(Box::new(|_, _| (500, "down".into(), None)));
        let err = github(&broken, "tok").unwrap_err().to_string();
        assert!(err.contains("HTTP 500 down"), "{err}");
    }

    #[test]
    fn bitbucket_lists_every_workspace_and_falls_back_to_basic_auth() {
        let basic = format!(
            "Basic {}",
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, "me:tok")
        );
        let base = Arc::new(Mutex::new(String::new()));
        let next_base = base.clone();
        let (url, seen) = serve(Box::new(move |path, auth| {
            if auth != basic {
                return (401, "{}".into(), None);
            }
            let repo = |name: &str, updated: &str| {
                format!(
                    r#"{{"full_name":"{name}","is_private":true,"updated_on":"{updated}","description":"","links":{{"clone":[{{"name":"https","href":"https://me@bitbucket.org/{name}.git"}},{{"name":"ssh","href":"git@bitbucket.org:{name}.git"}}]}}}}"#
                )
            };
            let body = if path.starts_with("/user/workspaces") {
                r#"{"values":[{"workspace":{"slug":"studio"}},{"workspace":{"slug":"me"}}]}"#.into()
            } else if path.starts_with("/repositories/studio?") && path.contains("page=2") {
                format!(
                    r#"{{"values":[{}]}}"#,
                    repo("studio/b", "2026-03-01T00:00:00+00:00")
                )
            } else if path.starts_with("/repositories/studio?") {
                let next = format!(
                    "{}/repositories/studio?role=member&page=2",
                    next_base.lock().unwrap()
                );
                format!(
                    r#"{{"values":[{}],"next":"{next}"}}"#,
                    repo("studio/a", "2026-01-01T00:00:00+00:00")
                )
            } else if path.starts_with("/repositories/me?") {
                format!(
                    r#"{{"values":[{}]}}"#,
                    repo("me/c", "2026-02-01T00:00:00+00:00")
                )
            } else {
                return (404, "{}".into(), None);
            };
            (200, body, None)
        }));
        *base.lock().unwrap() = url.clone();

        let repos = bitbucket(&url, "me", "tok").unwrap().unwrap();
        let names: Vec<_> = repos.iter().map(|r| r.full_name.as_str()).collect();
        assert_eq!(names, ["studio/a", "studio/b", "me/c"]);
        assert_eq!(repos[0].https_url, "https://me@bitbucket.org/studio/a.git");
        assert_eq!(repos[0].ssh_url, "git@bitbucket.org:studio/a.git");
        assert!(repos[0].private);
        assert_eq!(
            seen.lock().unwrap().len(),
            5,
            "Bearer refused once, then Basic"
        );

        assert_eq!(bitbucket(&url, "me", "wrong").unwrap(), None);
    }

    #[test]
    fn bitbucket_paginates_workspaces() {
        let base = Arc::new(Mutex::new(String::new()));
        let server_base = base.clone();
        let (url, seen) = serve(Box::new(move |path, auth| {
            if auth != "Bearer tok" {
                return (401, "{}".into(), None);
            }
            let b = server_base.lock().unwrap().clone();
            let body = if path == "/user/workspaces?pagelen=100" {
                format!(
                    r#"{{"values":[{{"workspace":{{"slug":"w1"}}}}],"next":"{b}/user/workspaces?pagelen=100&page=2"}}"#
                )
            } else if path == "/user/workspaces?pagelen=100&page=2" {
                r#"{"values":[{"workspace":{"slug":"w2"}}]}"#.into()
            } else if path.starts_with("/repositories/w1?") {
                r#"{"values":[{"full_name":"w1/one","is_private":false,"updated_on":"","links":{"clone":[]}}]}"#.into()
            } else if path.starts_with("/repositories/w2?") {
                r#"{"values":[{"full_name":"w2/two","is_private":true,"updated_on":"","links":{"clone":[]}}]}"#.into()
            } else {
                return (404, "{}".into(), None);
            };
            (200, body, None)
        }));
        *base.lock().unwrap() = url.clone();

        let repos = bitbucket(&url, "me", "tok").unwrap().unwrap();
        let names: Vec<_> = repos.iter().map(|r| r.full_name.as_str()).collect();
        assert_eq!(names, ["w1/one", "w2/two"]);
        assert_eq!(seen.lock().unwrap().len(), 4);
    }

    #[test]
    fn lists_with_the_saved_login_and_forgets_one_only_to_replace_it() {
        let (api, _) = serve(Box::new(|_, auth| {
            if auth != "Bearer good" {
                return (401, "{}".into(), None);
            }
            let body = r#"[{"full_name":"me/old","pushed_at":"2026-01-01T00:00:00Z"},{"full_name":"me/new","pushed_at":"2026-02-01T00:00:00Z"}]"#;
            (200, body.into(), None)
        }));
        let repo = crate::testing::TestRepo::init();
        let store = repo.path().join("logins");
        let helper = format!("store --file='{}'", store.display()).replace('\\', "/");
        repo.git(&["config", "credential.helper", &helper]);
        let git = GitCli::new(&crate::git::locate().unwrap());
        let list = |login| list_from(&git, repo.path(), None, &api, Host::Github, login);
        let save = |token: &str| {
            std::fs::write(&store, format!("https://me:{token}@github.com\n")).unwrap();
        };

        let listed = list(Login::Saved).unwrap();
        assert_eq!((listed.access, listed.account), (Access::SignedOut, None));

        save("good");
        let listed = list(Login::Saved).unwrap();
        assert_eq!(listed.access, Access::Listed);
        assert_eq!(listed.account.as_deref(), Some("me"));
        let names: Vec<_> = listed.repos.iter().map(|r| r.full_name.as_str()).collect();
        assert_eq!(names, ["me/new", "me/old"], "newest first");

        save("expired");
        let listed = list(Login::Saved).unwrap();
        assert_eq!(listed.access, Access::Refused);
        assert_eq!(listed.account.as_deref(), Some("me"));
        assert!(listed.repos.is_empty());
        let kept = std::fs::read_to_string(&store).unwrap();
        assert!(kept.contains("expired"), "a refusal alone forgets nothing");

        list(Login::Replace).unwrap_err();
        assert_eq!(std::fs::read_to_string(&store).unwrap().trim(), "");
    }

    /// Lists this machine's own GitHub / Bitbucket repos with its saved logins.
    #[test]
    #[ignore = "needs network and saved logins"]
    fn lists_my_repos_here() {
        let git = GitCli::new(&crate::git::locate().unwrap());
        for host in [Host::Github, Host::Bitbucket] {
            let listed = list_repos(&git, host, Login::Saved).unwrap();
            println!(
                "{}: {:?} as {:?}, {} repos, newest {:?}",
                host.domain(),
                listed.access,
                listed.account,
                listed.repos.len(),
                listed.repos.first().map(|r| &r.full_name)
            );
        }
    }
}
