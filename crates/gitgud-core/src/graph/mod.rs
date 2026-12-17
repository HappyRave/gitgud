mod layout;
mod topology;

pub use layout::{Layout, MAX_LANES, Part, RowLayout, Segment, Stroke};
pub use topology::{Ghost, RefLabel, Topology};

use std::sync::{Arc, OnceLock};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use topology::TopologyUpdate;

use crate::repo::{Error, Repo, read_err};
use crate::task::Cancel;

/// How graph rows are ordered. Both show every child above its parents.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum GraphOrder {
    /// `git log --topo-order`: each line of history kept together.
    Ancestor,
    /// `git log --date-order`: commit time, lines of history interleaved.
    #[default]
    Date,
}

struct SearchRow {
    message: String,
    author: String,
}

/// A repository's commit graph: topology and lane checkpoints, built once.
pub struct Graph {
    topology: Topology,
    layout: Arc<Layout>,
    search_rows: Arc<OnceLock<Vec<Option<SearchRow>>>>,
    places: OnceLock<Vec<Place>>,
}

/// Lightweight recent-commit metadata returned by [`Repo::recent_commits`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: String,
    pub short_id: String,
    pub subject: String,
    pub author: String,
    pub time: i64,
    pub labels: Vec<RefLabel>,
}

/// One graph row, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// Full hex id; empty for the working-copy row.
    pub id: String,
    pub short_id: String,
    pub subject: String,
    pub author: String,
    /// Author time, seconds since the Unix epoch.
    pub time: i64,
    pub labels: Vec<RefLabel>,
    pub wip: bool,
    /// On a plan preview's planned commit: what the plan does to it.
    pub after: Option<String>,
    /// On a plan preview: a commit the plan replaces.
    pub faded: bool,
    /// Stash index (`stash@{n}`) when this row represents a stash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stash: Option<usize>,
    /// Agent proposal ID when this row represents an active proposal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<String>,
    pub place: Place,
    /// Its first parent's place, which a fixup rewrites too.
    pub parent_place: Place,
    pub layout: RowLayout,
}

/// Where a commit stands in the checked-out history, which decides what can be done to it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// Not in HEAD's history.
    #[default]
    Elsewhere,
    /// No merge from HEAD down to it: a plan can rewrite it.
    Straight,
    /// As `Straight`, but without a parent to rewrite it onto.
    First,
    /// A merge, or below one.
    BehindMerge,
}

/// Every row's [`Place`], for the commit HEAD points to.
fn places(topology: &Topology) -> Vec<Place> {
    let mut places = vec![Place::Elsewhere; topology.len()];
    let checked_out =
        |l: &RefLabel| matches!(l, RefLabel::Head | RefLabel::Branch { current: true, .. });
    let Some(head) = (0..topology.len()).find(|&row| topology.labels(row).iter().any(checked_out))
    else {
        return places;
    };
    places[head] = Place::BehindMerge;
    for row in head..topology.len() {
        if places[row] != Place::Elsewhere {
            for &parent in topology.parents(row) {
                places[parent as usize] = Place::BehindMerge;
            }
        }
    }
    let mut row = head;
    loop {
        match topology.parents(row) {
            [] => {
                places[row] = Place::First;
                break;
            }
            [parent] => {
                places[row] = Place::Straight;
                row = *parent as usize;
            }
            _ => break,
        }
    }
    places
}

impl Graph {
    /// Walks `repo` in `order` and lays out lanes. `wip` adds the working-copy row on top.
    ///
    /// # Errors
    /// [`Error::Read`] when the history can't be read.
    pub fn build(repo: &Repo, wip: bool, order: GraphOrder) -> Result<Self, Error> {
        Self::build_when(repo, order, || Ok(wip))
    }

    /// As [`Graph::build`], asking `wip` only once the history is walked.
    ///
    /// # Errors
    /// As [`Graph::build`], and `wip`'s.
    pub fn build_when(
        repo: &Repo,
        order: GraphOrder,
        wip: impl FnOnce() -> Result<bool, Error>,
    ) -> Result<Self, Error> {
        let topology = Topology::walk_when(repo, order, wip)?;
        let layout = Arc::new(Layout::build(&topology));
        Ok(Self {
            topology,
            layout,
            search_rows: Arc::default(),
            places: OnceLock::new(),
        })
    }

    pub fn refresh(
        &self,
        repo: &Repo,
        wip: bool,
        order: GraphOrder,
    ) -> Result<Option<Self>, Error> {
        match self.topology.refresh(repo, wip, order)? {
            TopologyUpdate::Unchanged => Ok(None),
            TopologyUpdate::LabelsOnly(topology) => Ok(Some(Self {
                topology,
                layout: self.layout.clone(),
                search_rows: self.search_rows.clone(),
                places: OnceLock::new(),
            })),
            TopologyUpdate::Incremental(topology) | TopologyUpdate::Full(topology) => {
                let layout = Arc::new(Layout::build(&topology));
                Ok(Some(Self {
                    topology,
                    layout,
                    search_rows: Arc::default(),
                    places: OnceLock::new(),
                }))
            }
        }
    }

    pub fn order(&self) -> GraphOrder {
        self.topology.order()
    }

    pub fn asked_wip(&self) -> bool {
        self.topology.asked_wip()
    }

    pub fn same_refs(&self, other: &Graph) -> bool {
        self.topology.same_refs(&other.topology)
    }

    /// The same history in `order`, sorted in memory: no walk.
    pub fn reorder(&self, order: GraphOrder) -> Self {
        let topology = self.topology.reorder(order);
        let layout = Arc::new(Layout::build(&topology));
        Self {
            topology,
            layout,
            search_rows: Arc::default(),
            places: OnceLock::new(),
        }
    }

    /// This graph with a history plan drawn in: `ghosts` (newest first) chained
    /// on top of commit `base`, above whichever of `base` and `tip` comes first,
    /// and the commits in `replaced` faded.
    ///
    /// # Errors
    /// [`Error::Refused`] when `tip` or `base` isn't in the graph.
    pub fn preview(
        &self,
        tip: gix::ObjectId,
        base: gix::ObjectId,
        ghosts: Vec<Ghost>,
        replaced: &[gix::ObjectId],
    ) -> Result<Self, Error> {
        let missing = |id: gix::ObjectId| Error::Refused(format!("{id} isn't in the graph"));
        let tip_row = self.topology.row_of(tip).ok_or_else(|| missing(tip))?;
        let base_row = self.topology.row_of(base).ok_or_else(|| missing(base))?;
        let faded: Vec<usize> = replaced
            .iter()
            .filter_map(|id| self.topology.row_of(*id))
            .collect();
        let topology =
            self.topology
                .with_ghosts(tip_row.min(base_row), ghosts, Some(base_row), &faded);
        let layout = Arc::new(Layout::build(&topology));
        Ok(Self {
            topology,
            layout,
            search_rows: Arc::default(),
            places: OnceLock::new(),
        })
    }

    /// Whether [`Graph::build`] with `wip` and `order` would give this same graph now.
    ///
    /// # Errors
    /// [`Error::Read`] when refs can't be read.
    pub fn is_current(&self, repo: &Repo, wip: bool, order: GraphOrder) -> Result<bool, Error> {
        self.topology.is_current(repo, wip, order)
    }

    /// Number of rows, the working-copy row included.
    pub fn len(&self) -> usize {
        self.topology.len()
    }

    pub fn is_empty(&self) -> bool {
        self.topology.is_empty()
    }

    /// The row of commit `id` (full hex), if it is in the graph.
    pub fn row_of(&self, id: &str) -> Option<usize> {
        let id = gix::ObjectId::from_hex(id.as_bytes()).ok()?;
        self.topology.row_of(id)
    }

    /// Rows whose message, author or ref labels contain `query` (case-insensitive),
    /// or whose id starts with it, in graph order. The working-copy row never matches.
    ///
    /// # Errors
    /// [`Error::Read`] when a commit can't be read.
    pub fn find(&self, repo: &Repo, query: &str) -> Result<Vec<usize>, Error> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let needle_ascii = trimmed.is_ascii();
        let needle = if needle_ascii {
            String::new()
        } else {
            trimmed.to_lowercase()
        };
        let hex_needle = trimmed.len() <= 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
        let cached = match self.search_rows.get() {
            Some(rows) => rows,
            None => {
                let built = (0..self.len())
                    .into_par_iter()
                    .map_init(
                        || repo.gix(),
                        |gix_repo, row| -> Result<Option<SearchRow>, Error> {
                            if self.topology.is_wip(row) || self.topology.ghost(row).is_some() {
                                return Ok(None);
                            }
                            let id = self.topology.id(row);
                            let commit = gix_repo.find_commit(id).map_err(read_err)?;
                            let message = commit.message_raw_sloppy().to_string();
                            let author = commit.author().map_err(read_err)?.name.to_string();
                            Ok(Some(SearchRow { message, author }))
                        },
                    )
                    .collect::<Result<Vec<_>, Error>>()?;
                self.search_rows.get_or_init(|| built)
            }
        };

        let mut hits = Vec::new();
        let mut hex_buf = [0u8; 64];
        for (row, meta) in cached.iter().enumerate() {
            let Some(meta) = meta.as_ref() else {
                continue;
            };
            let label_hit = self.topology.labels(row).iter().any(|l| match l {
                RefLabel::Branch { name, .. }
                | RefLabel::Remote { name }
                | RefLabel::Tag { name }
                | RefLabel::Stash { name }
                | RefLabel::Proposal { name } => {
                    contains_ignore_case(name, trimmed, &needle, needle_ascii)
                }
                RefLabel::Head => false,
            });
            if label_hit {
                hits.push(row);
                continue;
            }
            if hex_needle {
                let id = self.topology.id(row);
                let hex_len = id.kind().len_in_hex();
                let mut slice = &mut hex_buf[..hex_len];
                if id.write_hex_to(&mut slice).is_ok()
                    && trimmed.len() <= hex_len
                    && hex_buf[..trimmed.len()].eq_ignore_ascii_case(trimmed.as_bytes())
                {
                    hits.push(row);
                    continue;
                }
            }
            if contains_ignore_case(&meta.message, trimmed, &needle, needle_ascii)
                || contains_ignore_case(&meta.author, trimmed, &needle, needle_ascii)
            {
                hits.push(row);
            }
        }
        Ok(hits)
    }

    /// Rows whose commit changed a file whose path contains `query` (case-insensitive),
    /// against its first parent, in graph order. Slow the first time on a long history.
    ///
    /// # Errors
    /// [`Error::Read`] when a commit or tree can't be read, [`Error::Cancelled`].
    pub fn find_in_files(
        &self,
        repo: &Repo,
        query: &str,
        cancel: &Cancel,
    ) -> Result<Vec<usize>, Error> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let rows: Vec<usize> = (0..self.len())
            .filter(|&row| !self.topology.is_wip(row) && self.topology.ghost(row).is_none())
            .collect();
        let ids: Vec<gix::ObjectId> = rows.iter().map(|&row| self.topology.id(row)).collect();
        let paths = repo.changed_paths(&ids, cancel)?;
        Ok(rows
            .into_iter()
            .zip(paths)
            .filter(|(_, paths)| paths.contains(&needle))
            .map(|(row, _)| row)
            .collect())
    }

    /// Rows `start..start + count` with their commit metadata, clamped to the graph.
    ///
    /// # Errors
    /// [`Error::Read`] when a commit can't be read.
    pub fn rows(&self, repo: &Repo, start: usize, count: usize) -> Result<Vec<Row>, Error> {
        let repo = repo.gix();
        let places = self.places.get_or_init(|| places(&self.topology));
        self.layout
            .rows(&self.topology, start, count)
            .into_iter()
            .zip(start..)
            .map(|(layout, row)| {
                if self.topology.is_wip(row) {
                    return Ok(Row {
                        id: String::new(),
                        short_id: String::new(),
                        subject: "Uncommitted changes".into(),
                        author: String::new(),
                        time: 0,
                        labels: Vec::new(),
                        wip: true,
                        after: None,
                        faded: false,
                        stash: None,
                        proposal: None,
                        place: Place::Elsewhere,
                        parent_place: Place::Elsewhere,
                        layout,
                    });
                }
                if let Some(ghost) = self.topology.ghost(row) {
                    return Ok(Row {
                        id: String::new(),
                        short_id: String::new(),
                        subject: ghost.subject.clone(),
                        author: String::new(),
                        time: 0,
                        labels: Vec::new(),
                        wip: false,
                        after: Some(ghost.tag.clone()),
                        faded: false,
                        stash: None,
                        proposal: None,
                        place: Place::Elsewhere,
                        parent_place: Place::Elsewhere,
                        layout,
                    });
                }
                let id = self.topology.id(row);
                let commit = repo.find_commit(id).map_err(read_err)?;
                let message = commit.message().map_err(read_err)?;
                let author = commit.author().map_err(read_err)?;
                Ok(Row {
                    id: id.to_string(),
                    short_id: id.to_hex_with_len(7).to_string(),
                    subject: message.summary().to_string(),
                    author: author.name.to_string(),
                    time: author.time().map_err(read_err)?.seconds,
                    labels: self.topology.labels(row).to_vec(),
                    wip: false,
                    after: None,
                    faded: self.topology.stroke(row) == Stroke::Faded,
                    stash: self.topology.stash(row),
                    proposal: self.topology.proposal(row).map(str::to_owned),
                    place: places[row],
                    parent_place: self
                        .topology
                        .parents(row)
                        .first()
                        .map_or(Place::Elsewhere, |&p| places[p as usize]),
                    layout,
                })
            })
            .collect()
    }
}

fn contains_ignore_case(
    haystack: &str,
    raw_ascii_needle: &str,
    lower_unicode_needle: &str,
    needle_ascii: bool,
) -> bool {
    if needle_ascii {
        let nb = raw_ascii_needle.as_bytes();
        !nb.is_empty()
            && haystack
                .as_bytes()
                .windows(nb.len())
                .any(|w| w.eq_ignore_ascii_case(nb))
    } else {
        haystack.to_lowercase().contains(lower_unicode_needle)
    }
}

impl Repo {
    /// Reads up to `limit` newest commits without walking full repository history or laying out lanes.
    ///
    /// # Errors
    /// [`Error::Read`] when refs or commits can't be read.
    pub fn recent_commits(&self, limit: usize) -> Result<Vec<LogEntry>, Error> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let gix_repo = self.gix();
        let (tips, labels) = topology::tip_labels(&gix_repo)?;
        if tips.is_empty() {
            return Ok(Vec::new());
        }
        let walk = gix_repo
            .rev_walk(tips)
            .sorting(gix::revision::walk::Sorting::ByCommitTime(
                gix::traverse::commit::simple::CommitTimeOrder::NewestFirst,
            ))
            .all()
            .map_err(read_err)?;
        let mut out = Vec::with_capacity(limit.min(64));
        for info in walk.take(limit) {
            let info = info.map_err(read_err)?;
            let commit = gix_repo.find_commit(info.id).map_err(read_err)?;
            let message = commit.message().map_err(read_err)?;
            let author = commit.author().map_err(read_err)?;
            out.push(LogEntry {
                id: info.id.to_string(),
                short_id: info.id.to_hex_with_len(7).to_string(),
                subject: message.summary().to_string(),
                author: author.name.to_string(),
                time: author.time().map_err(read_err)?.seconds,
                labels: labels.get(&info.id).cloned().unwrap_or_default(),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_keeps_its_index_while_the_commits_are_the_same() {
        let test = crate::testing::TestRepo::init();
        test.write("a.txt", "1\n").commit_all("first");
        let repo = crate::repo::open(test.path()).unwrap();
        let next = |graph: &Graph| {
            graph
                .refresh(&repo, false, GraphOrder::Date)
                .unwrap()
                .unwrap()
        };
        let graph = Graph::build(&repo, false, GraphOrder::Date).unwrap();
        assert_eq!(graph.find(&repo, "first").unwrap(), [0]);

        test.git(&["tag", "shipped"]);
        let tagged = next(&graph);
        assert!(tagged.search_rows.get().is_some(), "not read again");
        assert_eq!(tagged.find(&repo, "shipped").unwrap(), [0]);

        test.write("a.txt", "2\n").commit_all("second");
        let grown = next(&tagged);
        assert_eq!(grown.find(&repo, "second").unwrap(), [0]);
        assert_eq!(grown.find(&repo, "first").unwrap(), [1]);
    }
}
