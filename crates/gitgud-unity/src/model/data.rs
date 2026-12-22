use serde::Serialize;

use super::guids::Guids;
use super::scriptable::scriptable_tables;
use super::tree::Files;
use crate::cli::GitCli;
use crate::repo::{Error, Repo};
use crate::table::{Table, TableDiff, diff_tables, read_tables};
use crate::version::Version;

/// The tables of a data file, compared across two versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct DataTables {
    /// "CSV", "JSON", "ScriptableObject · BoatDatabase"...
    pub kind: String,
    /// The earlier version had the file, so rows carry changes.
    pub compared: bool,
    pub tables: Vec<TableDiff>,
}

/// The tables in a CSV / TSV / JSON file or a ScriptableObject `.asset`, compared
/// between `before` (when the file is there) and `after`.
///
/// # Errors
/// [`Error::Refused`] when `after` has no such file or it can't be read as tables.
pub fn data_tables(
    repo: &Repo,
    git: Option<&GitCli>,
    path: &str,
    before: Option<&Version>,
    after: &Version,
) -> Result<DataTables, Error> {
    let read_with = |files: Option<Files<'_>>,
                     version: &Version|
     -> Result<(String, Vec<Table>), Error> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".asset") || lower.ends_with(".spriteatlas") {
            let files = match files {
                Some(f) => f.with_git(git),
                None => Files::new(repo, version)?.with_git(git),
            };
            let text = files
                .read_text(path)?
                .ok_or_else(|| Error::Refused(format!("{path} isn't in that version")))?;
            return scriptable_tables(&text, path, &Guids::new(&files));
        }
        let bytes =
            crate::preview::file_bytes(repo, git, path, version, crate::lfs::AUTO_FETCH_MAX_BYTES)?;
        let tables =
            read_tables(&bytes, path).map_err(|e| Error::Refused(format!("{path}: {e}")))?;
        let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
        Ok((ext.to_ascii_uppercase(), tables))
    };
    let (kind, after_tables) = read_with(None, after)?;
    let before_tables = match before {
        Some(v) => match Files::new(repo, v) {
            Ok(f) if f.contains(path) => Some(read_with(Some(f), v)?.1),
            _ => None,
        },
        None => None,
    };
    Ok(DataTables {
        kind,
        compared: before_tables.is_some(),
        tables: diff_tables(before_tables.as_deref(), &after_tables),
    })
}
