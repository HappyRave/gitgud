use super::meta::Meta;
use super::tree::Files;
use crate::cli::GitCli;
use crate::repo::{Error, Repo};
use crate::version::Version;

/// How many users of a material the "Your mesh" list offers.
const MAX_USERS: usize = 50;

/// Prefabs whose Animator plays the clip at `path` in `version`: controllers (and
/// override controllers) naming its GUID, then prefabs naming theirs; prefabs
/// first found first, at most [`MAX_USERS`].
///
/// # Errors
/// As [`material_users`].
pub fn clip_users(
    repo: &Repo,
    git: &GitCli,
    path: &str,
    version: &Version,
) -> Result<Vec<String>, Error> {
    let files = Files::new(repo, version)?;
    let mut users = Vec::new();
    'outer: for controller in files_naming(
        repo,
        git,
        &files,
        path,
        version,
        &["*.controller", "*.overrideController"],
    )? {
        for prefab in files_naming(repo, git, &files, &controller, version, &["*.prefab"])? {
            if !users.contains(&prefab) {
                users.push(prefab);
                if users.len() >= MAX_USERS {
                    break 'outer;
                }
            }
        }
    }
    Ok(users)
}

/// Prefabs and models that use the material at `path` in `version`, prefabs
/// first, at most [`MAX_USERS`]: files naming its GUID, found with `git grep`.
///
/// # Errors
/// [`Error::Command`] when git grep fails; [`Error::Read`] when the version can't be read.
pub fn material_users(
    repo: &Repo,
    git: &GitCli,
    path: &str,
    version: &Version,
) -> Result<Vec<String>, Error> {
    let files = Files::new(repo, version)?;
    let globs = [
        "*.prefab",
        "*.fbx.meta",
        "*.obj.meta",
        "*.gltf.meta",
        "*.glb.meta",
    ];
    let mut users: Vec<String> = files_naming(repo, git, &files, path, version, &globs)?
        .into_iter()
        .map(|l| l.strip_suffix(".meta").map_or(l.clone(), str::to_owned))
        .collect();
    users.sort_by_key(|p| (!p.to_ascii_lowercase().ends_with(".prefab"), p.clone()));
    users.truncate(MAX_USERS);
    Ok(users)
}

/// Files matching `globs` in `version` whose text names the GUID of `asset`
/// (read from its `.meta`), found with `git grep`.
fn files_naming(
    repo: &Repo,
    git: &GitCli,
    files: &Files<'_>,
    asset: &str,
    version: &Version,
    globs: &[&str],
) -> Result<Vec<String>, Error> {
    let Some(guid) = files
        .read_text(&format!("{asset}.meta"))?
        .as_deref()
        .and_then(Meta::guid_only)
    else {
        return Ok(Vec::new());
    };
    if matches!(version, Version::Yours | Version::Theirs | Version::Draft) {
        let mut hits = Vec::new();
        for p in files.paths() {
            let lower = p.to_ascii_lowercase();
            let matches_glob = globs.iter().any(|g| {
                let ext = g.strip_prefix('*').unwrap_or(g);
                lower.ends_with(ext)
            });
            if matches_glob {
                match files.read_text(p) {
                    Ok(Some(t)) if t.contains(guid.as_str()) => hits.push(p.clone()),
                    Ok(_) | Err(Error::NotDownloaded(_)) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        return Ok(hits);
    }
    let rev = match version {
        Version::Head => Some("HEAD".to_owned()),
        Version::Commit(id) => Some(id.clone()),
        Version::Parent(id) => {
            let gix = repo.gix();
            let oid = gix::ObjectId::from_hex(id.as_bytes()).map_err(crate::repo::read_err)?;
            let commit = gix.find_commit(oid).map_err(crate::repo::read_err)?;
            if commit.parent_ids().next().is_none() {
                return Ok(Vec::new());
            }
            Some(format!("{id}^"))
        }
        _ => None,
    };
    let mut args = vec!["grep", "--no-color", "-l", "-z", "-F", "-e", guid.as_str()];
    if matches!(version, Version::Index) {
        args.push("--cached");
    }
    if let Some(r) = &rev {
        args.push(r);
    }
    let icase_globs: Vec<String> = globs.iter().map(|g| format!(":(icase){g}")).collect();
    args.push("--");
    args.extend(icase_globs.iter().map(String::as_str));
    let (code, out, err) = git.run_status(repo.root(), &args, None)?;
    if code > 1 {
        return Err(Error::Command {
            command: "git grep".into(),
            message: err.trim().to_owned(),
        });
    }
    let prefix = rev.map(|r| format!("{r}:")).unwrap_or_default();
    Ok(out
        .split_terminator('\0')
        .map(|l| l.strip_prefix(&prefix).unwrap_or(l).to_owned())
        .collect())
}
