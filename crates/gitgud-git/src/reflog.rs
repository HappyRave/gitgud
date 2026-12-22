use serde::Serialize;

use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};

/// An operation recorded in git's reflog outside gitgud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReflogEntry {
    pub id: String,
    pub short_id: String,
    pub selector: String,
    pub action: String,
    pub time: i64,
}

impl Repo {
    /// Recent git reflog moves made outside gitgud (terminal, IDE, coding agents).
    ///
    /// # Errors
    /// [`Error::Command`] when `git reflog` fails.
    pub fn outside_reflog(&self, git: &GitCli, limit: usize) -> Result<Vec<ReflogEntry>, Error> {
        let repo = self.gix();
        if repo.head().map_err(read_err)?.is_unborn() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 200);
        let fetch_n = (limit.saturating_mul(4)).clamp(limit, 800).to_string();
        let out = git.run(
            self.root(),
            &[
                "reflog",
                "--date=unix",
                "--format=%H%x1f%h%x1f%gd%x1f%gs%x1f%ct",
                "-n",
                &fetch_n,
            ],
            None,
        )?;
        Ok(out
            .lines()
            .filter_map(|line| {
                let cols: Vec<&str> = line.split('\x1f').collect();
                if cols.len() < 5 {
                    return None;
                }
                if cols[3].starts_with("gitgud:") {
                    return None;
                }
                let action_time = cols[2]
                    .split_once("@{")
                    .and_then(|(_, rest)| rest.strip_suffix('}'))
                    .and_then(|ts| ts.trim().parse::<i64>().ok())
                    .unwrap_or_else(|| cols[4].trim().parse().unwrap_or(0));
                Some(ReflogEntry {
                    id: cols[0].to_owned(),
                    short_id: cols[1].to_owned(),
                    selector: cols[2].to_owned(),
                    action: cols[3].to_owned(),
                    time: action_time,
                })
            })
            .take(limit)
            .collect())
    }
}
