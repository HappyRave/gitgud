use std::collections::{HashMap, HashSet};
use std::fs;

use serde::{Deserialize, Serialize};

use crate::cli::{GitCli, command_error, failure_message};
use crate::diff::{BinarySide, binary_side_info, is_binary};
use crate::repo::{Error, Repo, Scratch, read_err};
use crate::unity_scan::is_unity_yaml_path;
use crate::worktree::write_from_git;

/// Conflict markers this long never occur in real files, so content that
/// itself contains `<<<<<<<` can't confuse the parser.
const MARKER: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConflictKind {
    UnityYaml,
    Code,
    /// LFS or other binary content, or one side deleted the file: pick a side.
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Conflict {
    pub path: String,
    pub kind: ConflictKind,
    /// Stored in git LFS.
    #[serde(default)]
    pub lfs: bool,
    /// Staged since the merge stopped.
    pub resolved: bool,
    /// How gitgud resolved it ("keep theirs", "use both"...), for the merge message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
}

/// Side of a conflict to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename = "MergeSide", rename_all = "camelCase")]
pub enum Side {
    Yours,
    Theirs,
}

/// The three versions of a conflicted text file, as git's merge chunks them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConflictText {
    pub chunks: Vec<Chunk>,
    /// Whether the merged file ends with a newline.
    pub final_newline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Chunk {
    /// Lines both sides agree on (or one side changed cleanly).
    Same { lines: Vec<String> },
    Conflict {
        yours: Vec<String>,
        base: Vec<String>,
        theirs: Vec<String>,
    },
}

/// Both sides of a conflict as the side picker shows them; `None` sides were deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ConflictSides {
    /// The ids of the three versions: another key is another conflict.
    pub key: String,
    pub yours: Option<BinarySide>,
    pub theirs: Option<BinarySide>,
}

impl Repo {
    /// The conflicted text file `path` chunked by git's own merge (`merge-file
    /// --diff3` over the three index stages).
    ///
    /// # Errors
    /// [`Error::NotText`] when `path` isn't a text file with both sides; [`Error::Refused`]
    /// when it isn't conflicted.
    pub fn conflict_text(&self, git: &GitCli, path: &str) -> Result<ConflictText, Error> {
        let [base, yours, theirs] = self.stages(path)?;
        let (Some(yours), Some(theirs)) = (yours, theirs) else {
            return Err(Error::NotText(format!("{path} was deleted on one side")));
        };
        let base = base.unwrap_or_default();
        if is_binary(&yours) || is_binary(&theirs) || is_binary(&base) {
            return Err(Error::NotText(format!("{path} is binary")));
        }
        let dir = Scratch::new(self, "merge-file")?;
        let (y, b, t) = (
            dir.write("yours", &yours)?,
            dir.write("base", &base)?,
            dir.write("theirs", &theirs)?,
        );
        let marker = format!("--marker-size={MARKER}");
        let args = [
            "merge-file",
            "-p",
            "--diff3",
            marker.as_str(),
            "-L",
            "yours",
            "-L",
            "base",
            "-L",
            "theirs",
            &y,
            &b,
            &t,
        ];
        let (code, out, err) = git.run_status_bytes(self.root(), &args, None)?;
        let form = TextForm::of(&[&base, &yours, &theirs]);
        let out = form.decode(&out);
        if !(0..=127).contains(&code) {
            return Err(command_error(&args, failure_message(&out, &err)));
        }
        Ok(ConflictText {
            final_newline: out.ends_with('\n'),
            chunks: parse_merge_file(&out),
        })
    }

    /// Resolves `path` with `content` already in work-tree form (an LFS file's own bytes),
    /// written as is and staged, so only git's clean filter runs.
    ///
    /// # Errors
    /// [`Error::Read`] / [`Error::Command`] when writing or staging fails.
    pub fn resolve_with_worktree(
        &self,
        git: &GitCli,
        path: &str,
        content: &str,
    ) -> Result<(), Error> {
        self.stages(path)?;
        let dest = self.root().join(path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(read_err)?;
        }
        fs::write(dest, content).map_err(read_err)?;
        git.run(
            self.root(),
            &["--literal-pathspecs", "add", "--", path],
            None,
        )
        .map(drop)
    }

    /// Resolves `path` with `content` (git form; a lone `\n` gets back the `\r\n`
    /// the conflicting sides use, and the bytes their encoding had, see
    /// [`TextForm`]): written through the work-tree filters (autocrlf...) and staged.
    ///
    /// # Errors
    /// [`Error::Read`] / [`Error::Command`] when writing or staging fails,
    /// [`Error::Refused`] when `content` has characters the file's encoding lacks.
    pub fn resolve_with(&self, git: &GitCli, path: &str, content: &str) -> Result<(), Error> {
        // Only conflicted index paths: never a path outside the work tree.
        let stages = self.stages(path)?;
        let sides: Vec<&[u8]> = stages.iter().flatten().map(Vec::as_slice).collect();
        let content = TextForm::of(&sides).encode(path, content)?;
        write_from_git(&self.gix(), self.root(), path, &content)?;
        git.run(
            self.root(),
            &["--literal-pathspecs", "add", "--", path],
            None,
        )
        .map(drop)
    }

    /// Resolves `path` by keeping one side whole (a deletion stays a deletion).
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn resolve_side(&self, git: &GitCli, path: &str, side: Side) -> Result<(), Error> {
        let [_, yours, theirs] = self.stages(path)?;
        let kept = match side {
            Side::Yours => yours,
            Side::Theirs => theirs,
        };
        let root = self.root();
        if kept.is_none() {
            return git
                .run(root, &["--literal-pathspecs", "rm", "-q", "--", path], None)
                .map(drop);
        }
        let flag = match side {
            Side::Yours => "--ours",
            Side::Theirs => "--theirs",
        };
        git.run(
            root,
            &["--literal-pathspecs", "checkout", flag, "--", path],
            None,
        )?;
        git.run(root, &["--literal-pathspecs", "add", "--", path], None)
            .map(drop)
    }

    /// Size and LFS hydration metadata of each side of conflicted `path`, for picking one.
    ///
    /// # Errors
    /// [`Error::Refused`] when `path` isn't conflicted.
    pub fn conflict_sides(&self, path: &str) -> Result<ConflictSides, Error> {
        let ids = self.stage_oids(path)?;
        let [_, yours, theirs] = self.stages(path)?;
        Ok(ConflictSides {
            key: ids
                .map(|id| id.map_or_else(String::new, |id| id.to_string()))
                .join(":"),
            yours: yours.as_deref().map(|b| binary_side_info(Some(self), b)),
            theirs: theirs.as_deref().map(|b| binary_side_info(Some(self), b)),
        })
    }

    /// Paths with conflict stages in the index, sorted.
    pub fn conflicted_paths(&self) -> Result<Vec<String>, Error> {
        let index = self.cached_index()?;
        let mut paths: Vec<String> = index
            .entries()
            .iter()
            .filter(|e| e.stage_raw() != 0)
            .map(|e| e.path(&index).to_string())
            .collect();
        paths.dedup();
        Ok(paths)
    }

    /// Stage 1–3 OIDs of a conflicted path from the cached index.
    pub fn stage_oids(&self, path: &str) -> Result<[Option<gix::ObjectId>; 3], Error> {
        let index = self.cached_index()?;
        let mut out = [None, None, None];
        let entries = index.entry_range(path.into()).unwrap_or_default();
        for e in &index.entries()[entries] {
            let stage = e.stage_raw();
            if (1..=3).contains(&stage) {
                out[stage as usize - 1] = Some(e.id);
            }
        }
        if out.iter().all(Option::is_none) {
            return Err(Error::Refused(format!("{path} is not conflicted")));
        }
        Ok(out)
    }

    /// Base, yours and theirs (stages 1–3) of a conflicted path; `None` where absent.
    pub fn stages(&self, path: &str) -> Result<[Option<Vec<u8>>; 3], Error> {
        let repo = self.gix();
        let oids = self.stage_oids(path)?;
        let mut out = [None, None, None];
        for (slot, oid) in out.iter_mut().zip(oids) {
            if let Some(id) = oid {
                *slot = Some(repo.find_blob(id).map_err(read_err)?.take_data());
            }
        }
        Ok(out)
    }

    pub(crate) fn classify(&self, paths: &[String]) -> Result<Vec<Conflict>, Error> {
        let lfs = self.lfs_paths(paths)?;
        let repo = self.gix();
        let index = self.cached_index()?;
        let mut stage_oids: HashMap<String, [Option<gix::ObjectId>; 3]> = HashMap::new();
        for e in index.entries() {
            let stage = e.stage_raw();
            if (1..=3).contains(&stage) {
                let p = e.path(&index).to_string();
                let slot = stage_oids.entry(p).or_insert([None, None, None]);
                slot[stage as usize - 1] = Some(e.id);
            }
        }

        let mut conflicts = Vec::with_capacity(paths.len());
        for path in paths {
            let stages = stage_oids
                .get(path.as_str())
                .filter(|s| s.iter().any(Option::is_some))
                .ok_or_else(|| Error::Refused(format!("{path} is not conflicted")))?;
            let [_, yours_oid, theirs_oid] = *stages;
            let one_side_deleted = yours_oid.is_none() || theirs_oid.is_none();
            let unity = is_unity_yaml_path(path);
            let is_binary_side = |oid: Option<gix::ObjectId>| -> Result<bool, Error> {
                let Some(oid) = oid else {
                    return Ok(false);
                };
                let blob = repo.find_blob(oid).map_err(read_err)?;
                Ok(is_binary(&blob.data))
            };
            let lfs = lfs.contains(path);
            let kind = if lfs
                || one_side_deleted
                || is_binary_side(yours_oid)?
                || is_binary_side(theirs_oid)?
            {
                ConflictKind::Binary
            } else if unity {
                ConflictKind::UnityYaml
            } else {
                ConflictKind::Code
            };
            conflicts.push(Conflict {
                path: path.clone(),
                kind,
                lfs,
                resolved: false,
                how: None,
            });
        }
        conflicts.sort_by(|a, b| {
            kind_order(a.kind)
                .cmp(&kind_order(b.kind))
                .then(a.path.cmp(&b.path))
        });
        Ok(conflicts)
    }

    pub(crate) fn ensure_no_conflicts(&self) -> Result<(), Error> {
        let left = self.conflicted_paths()?;
        if !left.is_empty() {
            return Err(Error::Refused(format!(
                "{} file(s) still conflicted",
                left.len()
            )));
        }
        Ok(())
    }
}

pub(crate) fn mark_resolved(conflicts: &mut [Conflict], now: &[String]) {
    let now: HashSet<&String> = now.iter().collect();
    for c in conflicts {
        c.resolved = !now.contains(&c.path);
        if !c.resolved {
            c.how = None;
        }
    }
}

/// Unity first, then code, then binaries (R4-A list order).
fn kind_order(kind: ConflictKind) -> u8 {
    match kind {
        ConflictKind::UnityYaml => 0,
        ConflictKind::Code => 1,
        ConflictKind::Binary => 2,
    }
}

/// `git merge-file` over three versions of a text file: the merged bytes, `None` when they conflict.
///
/// # Errors
/// [`Error::Command`] when git can't merge them.
pub(crate) fn merge_file(
    git: &GitCli,
    repo: &Repo,
    ours: &[u8],
    base: &[u8],
    theirs: &[u8],
) -> Result<Option<Vec<u8>>, Error> {
    let dir = Scratch::new(repo, "merge-file")?;
    let (o, b, t) = (
        dir.write("ours", ours)?,
        dir.write("base", base)?,
        dir.write("theirs", theirs)?,
    );
    let args = ["merge-file", "-p", "--quiet", &o, &b, &t];
    match git.run_status_bytes(repo.root(), &args, None)? {
        (0, out, _) => Ok(Some(out)),
        // The exit code counts the conflicts.
        (1..=127, ..) => Ok(None),
        (_, _, err) => Err(command_error(&args, err.trim().to_owned())),
    }
}

/// How a conflicted file's text maps to bytes, so the resolved text is written
/// back as the sides had it: line ends (`\r\n` when most lines of the sides use
/// it) and encoding (UTF-8, else one character per byte, which keeps any 8-bit
/// encoding exact).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextForm {
    crlf: bool,
    bytes: bool,
}

impl TextForm {
    fn of(sides: &[&[u8]]) -> Self {
        let (mut crlf, mut lf) = (0usize, 0usize);
        for side in sides {
            for line in side.split_inclusive(|b| *b == b'\n') {
                if line.ends_with(b"\r\n") {
                    crlf += 1;
                } else if line.ends_with(b"\n") {
                    lf += 1;
                }
            }
        }
        Self {
            crlf: crlf > lf,
            bytes: sides.iter().any(|s| std::str::from_utf8(s).is_err()),
        }
    }

    /// `merge-file`'s output as text: lines lose `\r` later, in [`parse_merge_file`].
    fn decode(self, out: &[u8]) -> String {
        if self.bytes {
            out.iter().map(|&b| char::from(b)).collect()
        } else {
            String::from_utf8_lossy(out).into_owned()
        }
    }

    fn encode(self, path: &str, text: &str) -> Result<Vec<u8>, Error> {
        let text = if self.crlf {
            let mut out = String::with_capacity(text.len() + text.len() / 32);
            let mut prev = '\0';
            for c in text.chars() {
                if c == '\n' && prev != '\r' {
                    out.push('\r');
                }
                out.push(c);
                prev = c;
            }
            std::borrow::Cow::Owned(out)
        } else {
            std::borrow::Cow::Borrowed(text)
        };
        if !self.bytes {
            return Ok(text.into_owned().into_bytes());
        }
        text.chars()
            .map(|c| u8::try_from(u32::from(c)).ok())
            .collect::<Option<Vec<u8>>>()
            .ok_or_else(|| {
                Error::Refused(format!(
                    "{path} isn't UTF-8, so it can only hold the characters it already uses"
                ))
            })
    }
}

/// Splits `git merge-file --diff3` output (with [`MARKER`]-long markers) into
/// chunks. Line texts lose their line ending.
fn parse_merge_file(text: &str) -> Vec<Chunk> {
    let open = "<".repeat(MARKER);
    let base_mark = "|".repeat(MARKER);
    let mid = "=".repeat(MARKER);
    let close = ">".repeat(MARKER);
    let is = |line: &str, m: &str| line == m || line.starts_with(&format!("{m} "));

    let mut chunks = Vec::new();
    let mut same: Vec<String> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if !is(line, &open) {
            same.push(line.to_owned());
            continue;
        }
        if !same.is_empty() {
            chunks.push(Chunk::Same {
                lines: std::mem::take(&mut same),
            });
        }
        let (mut yours, mut base, mut theirs) = (Vec::new(), Vec::new(), Vec::new());
        let mut part = 0;
        for l in lines.by_ref() {
            if is(l, &base_mark) {
                part = 1;
            } else if is(l, &mid) {
                part = 2;
            } else if is(l, &close) {
                break;
            } else {
                [&mut yours, &mut base, &mut theirs][part].push(l.to_owned());
            }
        }
        chunks.push(Chunk::Conflict {
            yours,
            base,
            theirs,
        });
    }
    if !same.is_empty() {
        chunks.push(Chunk::Same { lines: same });
    }
    chunks
}
