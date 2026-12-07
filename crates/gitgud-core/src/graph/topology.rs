use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use gix::ObjectId;
use gix::traverse::commit::topo;
use serde::Serialize;

use super::{GraphOrder, Stroke};
use crate::repo::{Error, Repo, read_err};

/// A ref pointing at a commit, as drawn on its graph row.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RefLabel {
    /// HEAD when detached.
    Head,
    Branch {
        name: String,
        current: bool,
    },
    Remote {
        name: String,
    },
    Tag {
        name: String,
    },
    Stash {
        name: String,
    },
    Proposal {
        name: String,
    },
}

#[derive(Clone, Copy)]
enum RowSource {
    Wip,
    Commit(u32),
    Extra(u32),
    Ghost,
}

/// Every commit reachable from branches, remote branches, tags and HEAD, in
/// `git rev-list --topo-order` or `--date-order` order, with parents as row numbers. Optionally
/// starts with a virtual "uncommitted changes" row whose parent is HEAD.
pub struct Topology {
    row_source: Vec<RowSource>,
    commit_to_row: Vec<u32>,
    hash: gix::hash::Kind,
    parent_start: Vec<u32>,
    parents: Vec<u32>,
    extra_labels: HashMap<u32, Vec<RefLabel>>,
    wip: bool,
    asked_wip: bool,
    order: GraphOrder,
    refs: RefSnapshot,
    /// Rows drawn other than solid: a history plan's preview or stash links.
    strokes: HashMap<u32, Stroke>,
    /// Planned commits of a preview, which exist in no repository.
    ghosts: HashMap<u32, Ghost>,
    /// Stash rows (`row -> stash@{index}`), spliced above their base commit.
    stashes: HashMap<u32, usize>,
    /// Ordered stash commit OIDs at walk time, so `is_current` spots stash changes.
    stash_refs: Vec<ObjectId>,
    /// Active agent proposal rows (`row -> proposal_id`), spliced above their base commit.
    proposals: HashMap<u32, String>,
    /// Ordered proposal commit OIDs at walk time, so `is_current` spots proposal changes.
    proposal_refs: Vec<ObjectId>,
    /// What the walk read, so [`Topology::reorder`] sorts again without walking.
    history: Arc<History>,
}

/// Every commit the walk reached, by index, in no particular order.
#[derive(Default)]
struct History {
    ids: Vec<ObjectId>,
    index_of: HashMap<ObjectId, u32>,
    parent_start: Vec<u32>,
    /// Parent indices, first parent first; parents cut off by a shallow clone left out.
    parents: Vec<u32>,
    /// Committer time, seconds.
    times: Vec<i64>,
    /// The refs' commits, deduplicated, in the order the refs were read.
    tips: Vec<u32>,
    labels: HashMap<u32, Vec<RefLabel>>,
    /// Stash and proposal rows: proposals first, then stashes, each above its base commit
    /// (on top without one).
    extras: Vec<(ObjectId, Option<u32>, ExtraRow)>,
    /// The commit the working-copy row sits on.
    wip_parent: Option<u32>,
}

#[derive(Clone)]
enum ExtraRow {
    Stash(usize),
    Proposal(String),
}

impl History {
    fn parents(&self, i: u32) -> &[u32] {
        &self.parents
            [self.parent_start[i as usize] as usize..self.parent_start[i as usize + 1] as usize]
    }

    /// The commits in `order`, every child before its parents: gix's topo walk (and so `git
    /// log`) run over the walked commits. A commit is queued once all its children are out;
    /// Ancestor pops the queue as a stack, Date by newest commit time.
    fn sorted(&self, order: GraphOrder) -> Vec<u32> {
        let n = self.ids.len();
        // One more than the children still to come, as gix counts.
        let mut indegree = vec![1u32; n];
        for &p in &self.parents {
            indegree[p as usize] += 1;
        }
        let mut out = Vec::with_capacity(n);
        let expand = |c: u32, indegree: &mut [u32], push: &mut dyn FnMut(u32)| {
            for &p in self.parents(c) {
                indegree[p as usize] -= 1;
                if indegree[p as usize] == 1 {
                    push(p);
                }
            }
        };
        let starts = self
            .tips
            .iter()
            .copied()
            .filter(|&t| indegree[t as usize] == 1);
        match order {
            GraphOrder::Ancestor => {
                let mut stack: Vec<u32> = starts.collect();
                stack.sort_by_key(|&t| self.times[t as usize]);
                while let Some(c) = stack.pop() {
                    out.push(c);
                    expand(c, &mut indegree, &mut |p| stack.push(p));
                }
            }
            GraphOrder::Date => {
                let mut heap: BinaryHeap<ByTime> = BinaryHeap::with_capacity(self.tips.len());
                for t in starts {
                    heap.push(ByTime(self.times[t as usize], t));
                }
                while let Some(ByTime(_, c)) = heap.pop() {
                    out.push(c);
                    expand(c, &mut indegree, &mut |p| {
                        heap.push(ByTime(self.times[p as usize], p))
                    });
                }
            }
        }
        out
    }
}

/// A commit keyed by time alone, like gix's priority queue, so ties pop as they do there.
struct ByTime(i64, u32);

impl PartialEq for ByTime {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for ByTime {}

impl PartialOrd for ByTime {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ByTime {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

/// A commit a history plan would create, drawn as a dashed "after" row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ghost {
    pub subject: String,
    /// What the plan does to it: "reworded", "+ fixup folded in"...
    pub tag: String,
}

/// Every drawn ref and where it points, sorted: equal snapshots mean equal history.
type RefSnapshot = Vec<(ObjectId, RefLabel)>;

fn snapshot(labels_by_id: &HashMap<ObjectId, Vec<RefLabel>>) -> RefSnapshot {
    let mut refs: RefSnapshot = labels_by_id
        .iter()
        .flat_map(|(id, labels)| labels.iter().map(|l| (*id, l.clone())))
        .collect();
    refs.sort();
    refs
}

impl Topology {
    /// Whether walking `repo` with `wip` now would give this same topology: no
    /// ref, tag, stash or HEAD has moved, the WIP row is still wanted (or not)
    /// and the order is the same.
    ///
    /// # Errors
    /// [`Error::Read`] when refs can't be read.
    pub fn is_current(&self, repo: &Repo, wip: bool, order: GraphOrder) -> Result<bool, Error> {
        if wip != self.asked_wip || order != self.order {
            return Ok(false);
        }
        let stash_refs = current_stash_ids(repo)?;
        if stash_refs != self.stash_refs {
            return Ok(false);
        }
        let proposal_refs = current_proposal_ids(repo)?;
        if proposal_refs != self.proposal_refs {
            return Ok(false);
        }
        let (_, labels_by_id) = tips(&repo.gix())?;
        Ok(snapshot(&labels_by_id) == self.refs)
    }

    pub fn same_refs(&self, other: &Topology) -> bool {
        self.refs == other.refs
            && self.stash_refs == other.stash_refs
            && self.proposal_refs == other.proposal_refs
    }

    /// Walks the whole history of `repo`, using its commit-graph file if present.
    /// With `wip`, row 0 is the working copy, on top of HEAD; it is left out when
    /// HEAD has no commit yet. Stashes sit directly above their base commit.
    ///
    /// # Errors
    /// [`Error::Read`] when refs or commits can't be read.
    pub fn walk(repo: &Repo, wip: bool, order: GraphOrder) -> Result<Self, Error> {
        let stash_list = repo.stashes()?;
        let active_proposals = crate::proposals::active_proposal_refs(repo)?;
        let repo = repo.gix();
        let (tips, labels_by_id) = tips(&repo)?;
        let wip_parent = if wip {
            repo.head_id().ok().map(gix::Id::detach)
        } else {
            None
        };
        let refs = snapshot(&labels_by_id);

        // Any order serves: `History::sorted` puts the commits in `order` afterwards.
        let walk =
            topo::Builder::from_iters(&repo.objects, tips.iter().copied(), None::<Vec<ObjectId>>)
                .sorting(topo::Sorting::TopoOrder)
                .with_commit_graph(repo.commit_graph_if_enabled().map_err(read_err)?)
                .build()
                .map_err(read_err)?;
        let mut walked = Vec::new();
        for info in walk {
            let info = info.map_err(read_err)?;
            walked.push((info.id, info.parent_ids, info.commit_time.unwrap_or(0)));
        }

        let index_of: HashMap<ObjectId, u32> = walked
            .iter()
            .enumerate()
            .map(|(i, (id, _, _))| (*id, to_u32(i)))
            .collect();
        let mut history = History {
            ids: Vec::with_capacity(walked.len()),
            index_of,
            parent_start: Vec::with_capacity(walked.len() + 1),
            parents: Vec::with_capacity(walked.len() + walked.len() / 8),
            times: Vec::with_capacity(walked.len()),
            ..History::default()
        };
        for (id, parent_ids, time) in walked {
            history.parent_start.push(to_u32(history.parents.len()));
            // A parent missing from the walk is cut off by a shallow clone.
            history.parents.extend(
                parent_ids
                    .iter()
                    .filter_map(|p| history.index_of.get(p).copied()),
            );
            history.ids.push(id);
            history.times.push(time);
        }
        history.parent_start.push(to_u32(history.parents.len()));
        let mut seen = HashSet::new();
        history.tips = tips
            .iter()
            .filter(|t| seen.insert(**t))
            .filter_map(|t| history.index_of.get(t).copied())
            .collect();
        history.labels = labels_by_id
            .into_iter()
            .filter_map(|(id, mut labels)| {
                labels.sort_by_key(label_order);
                history.index_of.get(&id).map(|&i| (i, labels))
            })
            .collect();
        history.wip_parent = wip_parent.and_then(|h| history.index_of.get(&h).copied());

        let mut stash_refs = Vec::with_capacity(stash_list.len());
        let mut proposal_refs = Vec::with_capacity(active_proposals.len());
        for (pid, commit_oid, base_oid) in active_proposals {
            proposal_refs.push(commit_oid);
            let base = history.index_of.get(&base_oid).copied();
            history
                .extras
                .push((commit_oid, base, ExtraRow::Proposal(pid)));
        }
        for s in stash_list {
            let Ok(oid) = ObjectId::from_hex(s.id.as_bytes()) else {
                continue;
            };
            stash_refs.push(oid);
            let base = ObjectId::from_hex(s.parent_id.as_bytes())
                .ok()
                .and_then(|p| history.index_of.get(&p).copied());
            history.extras.push((oid, base, ExtraRow::Stash(s.index)));
        }

        let mut topology = Self::assemble(Arc::new(history), order, repo.object_hash());
        topology.asked_wip = wip;
        topology.refs = refs;
        topology.stash_refs = stash_refs;
        topology.proposal_refs = proposal_refs;
        Ok(topology)
    }

    /// The same history in `order`, without walking it again. Drops a history plan's ghosts.
    pub fn reorder(&self, order: GraphOrder) -> Self {
        let mut topology = Self::assemble(self.history.clone(), order, self.hash);
        topology.asked_wip = self.asked_wip;
        topology.refs = self.refs.clone();
        topology.stash_refs = self.stash_refs.clone();
        topology.proposal_refs = self.proposal_refs.clone();
        topology
    }

    /// Rows from `history` in `order`: the working-copy row on top, stash and proposal rows
    /// directly above their base commit.
    fn assemble(history: Arc<History>, order: GraphOrder, hash: gix::hash::Kind) -> Self {
        let sorted = history.sorted(order);
        let mut position = vec![0u32; history.ids.len()];
        for (pos, &i) in sorted.iter().enumerate() {
            position[i as usize] = to_u32(pos);
        }
        let mut before: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut at_top = Vec::new();
        for (e, (_, base, _)) in history.extras.iter().enumerate() {
            match base {
                Some(b) => before.entry(position[*b as usize]).or_default().push(e),
                None => at_top.push(e),
            }
        }
        // Each row as a commit index or an extra's index.
        enum Slot {
            Commit(u32),
            Extra(usize),
        }
        let mut slots = Vec::with_capacity(sorted.len() + history.extras.len());
        slots.extend(at_top.into_iter().map(Slot::Extra));
        for (pos, &i) in sorted.iter().enumerate() {
            if let Some(list) = before.remove(&to_u32(pos)) {
                slots.extend(list.into_iter().map(Slot::Extra));
            }
            slots.push(Slot::Commit(i));
        }

        let offset = usize::from(history.wip_parent.is_some());
        let mut commit_to_row = vec![0u32; history.ids.len()];
        for (row, slot) in slots.iter().enumerate() {
            if let Slot::Commit(i) = slot {
                commit_to_row[*i as usize] = to_u32(row + offset);
            }
        }

        let rows = slots.len() + offset;
        let mut topology = Self {
            row_source: Vec::with_capacity(rows),
            commit_to_row,
            hash,
            parent_start: Vec::with_capacity(rows + 1),
            parents: Vec::with_capacity(history.parents.len() + rows - history.ids.len() + 1),
            extra_labels: HashMap::with_capacity(history.extras.len()),
            wip: history.wip_parent.is_some(),
            asked_wip: false,
            order,
            refs: Vec::new(),
            strokes: HashMap::new(),
            ghosts: HashMap::new(),
            stashes: HashMap::new(),
            stash_refs: Vec::new(),
            proposals: HashMap::new(),
            proposal_refs: Vec::new(),
            history: history.clone(),
        };
        if let Some(head) = history.wip_parent {
            topology.parent_start.push(0);
            topology.parents.push(topology.commit_to_row[head as usize]);
            topology.row_source.push(RowSource::Wip);
        }
        for (i, slot) in slots.into_iter().enumerate() {
            let row = to_u32(i + offset);
            topology.parent_start.push(to_u32(topology.parents.len()));
            match slot {
                Slot::Commit(c) => {
                    topology.parents.extend(
                        history
                            .parents(c)
                            .iter()
                            .map(|&p| topology.commit_to_row[p as usize]),
                    );
                    topology.row_source.push(RowSource::Commit(c));
                }
                Slot::Extra(e) => {
                    let (_, base, kind) = &history.extras[e];
                    topology
                        .parents
                        .extend(base.map(|b| topology.commit_to_row[b as usize]));
                    topology.strokes.insert(row, Stroke::Dashed);
                    match kind {
                        ExtraRow::Stash(idx) => {
                            topology.stashes.insert(row, *idx);
                            topology.extra_labels.insert(
                                row,
                                vec![RefLabel::Stash {
                                    name: format!("stash@{{{idx}}}"),
                                }],
                            );
                        }
                        ExtraRow::Proposal(pid) => {
                            let short = pid.chars().take(12).collect::<String>();
                            topology.proposals.insert(row, pid.clone());
                            topology
                                .extra_labels
                                .insert(row, vec![RefLabel::Proposal { name: short }]);
                        }
                    }
                    topology.row_source.push(RowSource::Extra(to_u32(e)));
                }
            }
        }
        topology.parent_start.push(to_u32(topology.parents.len()));
        topology
    }

    pub fn len(&self) -> usize {
        self.row_source.len()
    }

    pub fn order(&self) -> GraphOrder {
        self.order
    }

    pub fn asked_wip(&self) -> bool {
        self.asked_wip
    }

    pub fn is_empty(&self) -> bool {
        self.row_source.is_empty()
    }

    /// The commit id; a null id for the working-copy or planned ghost rows.
    pub fn id(&self, row: usize) -> ObjectId {
        match self.row_source[row] {
            RowSource::Commit(c) => self.history.ids[c as usize],
            RowSource::Extra(e) => self.history.extras[e as usize].0,
            RowSource::Wip | RowSource::Ghost => ObjectId::null(self.hash),
        }
    }

    /// Whether `row` is the virtual working-copy row.
    pub fn is_wip(&self, row: usize) -> bool {
        self.wip && row == 0
    }

    /// Parent rows, first parent first. Always greater than `row`.
    pub fn parents(&self, row: usize) -> &[u32] {
        let start = self.parent_start[row] as usize;
        let end = self.parent_start[row + 1] as usize;
        &self.parents[start..end]
    }

    pub fn labels(&self, row: usize) -> &[RefLabel] {
        match self.row_source[row] {
            RowSource::Commit(c) => self.history.labels.get(&c).map_or(&[], Vec::as_slice),
            RowSource::Extra(_) => self
                .extra_labels
                .get(&to_u32(row))
                .map_or(&[], Vec::as_slice),
            RowSource::Wip | RowSource::Ghost => &[],
        }
    }

    pub fn stroke(&self, row: usize) -> Stroke {
        self.strokes.get(&to_u32(row)).copied().unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn set_stroke(&mut self, row: usize, stroke: Stroke) {
        self.strokes.insert(to_u32(row), stroke);
    }

    /// The planned commit drawn on `row`, if it is one.
    pub fn ghost(&self, row: usize) -> Option<&Ghost> {
        self.ghosts.get(&to_u32(row))
    }

    /// The stash index (`stash@{index}`) if `row` is a stash row.
    pub fn stash(&self, row: usize) -> Option<usize> {
        self.stashes.get(&to_u32(row)).copied()
    }

    /// The proposal ID if `row` represents an active agent proposal.
    pub fn proposal(&self, row: usize) -> Option<&str> {
        self.proposals.get(&to_u32(row)).map(String::as_str)
    }

    /// The row of commit `id`, if it is in the graph.
    pub fn row_of(&self, id: ObjectId) -> Option<usize> {
        self.history
            .index_of
            .get(&id)
            .and_then(|&c| self.commit_to_row.get(c as usize).map(|&r| r as usize))
    }

    /// A copy with `ghosts` (newest first) inserted as a chain before row `at`,
    /// the oldest on top of row `base` (or a root when `None`), and the rows of
    /// `faded` drawn faded: the preview of a history plan.
    ///
    /// # Panics
    /// When `base` is above `at`, or `at` is above the working-copy row.
    pub fn with_ghosts(
        &self,
        at: usize,
        ghosts: Vec<Ghost>,
        base: Option<usize>,
        faded: &[usize],
    ) -> Self {
        assert!(at >= usize::from(self.wip) && at <= self.len());
        assert!(
            base.is_none_or(|b| b >= at),
            "ghosts must sit above their base"
        );
        let k = ghosts.len();
        let moved = |r: usize| if r < at { r } else { r + k };
        let mut strokes: HashMap<u32, Stroke> = HashMap::new();
        let stashes: HashMap<u32, usize> = self
            .stashes
            .iter()
            .map(|(&r, &idx)| {
                let nr = to_u32(moved(r as usize));
                strokes.insert(nr, Stroke::Dashed);
                (nr, idx)
            })
            .collect();
        let proposals: HashMap<u32, String> = self
            .proposals
            .iter()
            .map(|(&r, pid)| {
                let nr = to_u32(moved(r as usize));
                strokes.insert(nr, Stroke::Dashed);
                (nr, pid.clone())
            })
            .collect();
        let commit_to_row = self
            .commit_to_row
            .iter()
            .map(|&r| to_u32(moved(r as usize)))
            .collect();
        let mut t = Self {
            row_source: Vec::with_capacity(self.len() + k),
            commit_to_row,
            hash: self.hash,
            parent_start: Vec::with_capacity(self.len() + k + 1),
            parents: Vec::with_capacity(self.parents.len() + k),
            extra_labels: self
                .extra_labels
                .iter()
                .map(|(r, l)| (to_u32(moved(*r as usize)), l.clone()))
                .collect(),
            wip: self.wip,
            asked_wip: self.asked_wip,
            order: self.order,
            refs: self.refs.clone(),
            strokes,
            ghosts: HashMap::new(),
            stashes,
            stash_refs: self.stash_refs.clone(),
            proposals,
            proposal_refs: self.proposal_refs.clone(),
            history: self.history.clone(),
        };
        let push_old = |t: &mut Self, row: usize| {
            t.parent_start.push(to_u32(t.parents.len()));
            t.parents
                .extend(self.parents(row).iter().map(|&p| to_u32(moved(p as usize))));
            t.row_source.push(self.row_source[row]);
        };
        for row in 0..at {
            push_old(&mut t, row);
        }
        for (i, ghost) in ghosts.into_iter().enumerate() {
            let row = at + i;
            t.parent_start.push(to_u32(t.parents.len()));
            if i + 1 < k {
                t.parents.push(to_u32(row + 1));
            } else if let Some(b) = base {
                t.parents.push(to_u32(moved(b)));
            }
            t.row_source.push(RowSource::Ghost);
            t.ghosts.insert(to_u32(row), ghost);
            t.strokes.insert(to_u32(row), Stroke::Dashed);
        }
        for row in at..self.len() {
            push_old(&mut t, row);
        }
        t.parent_start.push(to_u32(t.parents.len()));
        for &row in faded {
            t.strokes.insert(to_u32(moved(row)), Stroke::Faded);
        }
        t
    }

    /// A topology from explicit parent rows, for layout tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn from_parents(parents: &[&[u32]]) -> Self {
        let mut t = Self {
            row_source: (0..parents.len())
                .map(|i| RowSource::Commit(to_u32(i)))
                .collect(),
            commit_to_row: (0..parents.len()).map(to_u32).collect(),
            hash: gix::hash::Kind::Sha1,
            parent_start: Vec::new(),
            parents: Vec::new(),
            extra_labels: HashMap::new(),
            wip: false,
            asked_wip: false,
            order: GraphOrder::Ancestor,
            refs: Vec::new(),
            strokes: HashMap::new(),
            ghosts: HashMap::new(),
            stashes: HashMap::new(),
            stash_refs: Vec::new(),
            proposals: HashMap::new(),
            proposal_refs: Vec::new(),
            history: Arc::new(History {
                ids: vec![ObjectId::null(gix::hash::Kind::Sha1); parents.len()],
                ..History::default()
            }),
        };
        for (row, ps) in parents.iter().enumerate() {
            assert!(
                ps.iter()
                    .all(|&p| p as usize > row && (p as usize) < parents.len()),
                "row {row}: parents must come later in the list"
            );
            t.parent_start.push(to_u32(t.parents.len()));
            t.parents.extend_from_slice(ps);
        }
        t.parent_start.push(to_u32(t.parents.len()));
        t
    }
}

fn current_stash_ids(repo: &Repo) -> Result<Vec<ObjectId>, Error> {
    Ok(repo
        .stashes()?
        .into_iter()
        .filter_map(|s| ObjectId::from_hex(s.id.as_bytes()).ok())
        .collect())
}

fn current_proposal_ids(repo: &Repo) -> Result<Vec<ObjectId>, Error> {
    Ok(crate::proposals::active_proposal_refs(repo)?
        .into_iter()
        .map(|(_, oid, _)| oid)
        .collect())
}

pub(crate) type TipLabels = (Vec<ObjectId>, HashMap<ObjectId, Vec<RefLabel>>);

pub(crate) fn tip_labels(repo: &gix::Repository) -> Result<TipLabels, Error> {
    let (tips, mut labels) = tips(repo)?;
    for list in labels.values_mut() {
        list.sort_by_key(label_order);
    }
    Ok((tips, labels))
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).expect("more than u32::MAX commits")
}

fn label_order(label: &RefLabel) -> (u8, String) {
    match label {
        RefLabel::Head => (0, String::new()),
        RefLabel::Branch {
            current: true,
            name,
        } => (0, name.clone()),
        RefLabel::Branch { name, .. } => (1, name.clone()),
        RefLabel::Remote { name } => (2, name.clone()),
        RefLabel::Tag { name } => (3, name.clone()),
        RefLabel::Stash { name } => (4, name.clone()),
        RefLabel::Proposal { name } => (5, name.clone()),
    }
}

type Tips = (Vec<ObjectId>, HashMap<ObjectId, Vec<RefLabel>>);

fn tips(repo: &gix::Repository) -> Result<Tips, Error> {
    let mut tips = Vec::new();
    let mut labels: HashMap<ObjectId, Vec<RefLabel>> = HashMap::new();

    let head = repo.head().map_err(read_err)?;
    let current = match head.detach_repo() {
        gix::HeadOwned::Symbolic(r) => Some(r.name),
        gix::HeadOwned::Detached { target, .. } => {
            tips.push(target);
            labels.entry(target).or_default().push(RefLabel::Head);
            None
        }
        gix::HeadOwned::Unborn(_) => None,
    };

    let platform = repo.references().map_err(read_err)?;
    for reference in platform.all().map_err(read_err)? {
        let mut reference = reference.map_err(|e| Error::Read(e.to_string()))?;
        if matches!(reference.target(), gix::refs::TargetRef::Symbolic(_)) {
            continue;
        }
        let full = reference.name().as_bstr().to_string();
        let short = reference.name().shorten().to_string();
        let label = if full.starts_with("refs/heads/") {
            RefLabel::Branch {
                current: current
                    .as_ref()
                    .is_some_and(|c| c.as_ref() == reference.name()),
                name: short,
            }
        } else if full.starts_with("refs/remotes/") {
            RefLabel::Remote { name: short }
        } else if full.starts_with("refs/tags/") {
            RefLabel::Tag { name: short }
        } else {
            continue;
        };
        // Tags may point at trees or blobs; only commits are drawn.
        let Ok(commit) = reference.peel_to_kind(gix::object::Kind::Commit) else {
            continue;
        };
        tips.push(commit.id);
        labels.entry(commit.id).or_default().push(label);
    }
    Ok((tips, labels))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use proptest::prelude::*;
    use proptest::sample::Index;

    use super::*;
    use crate::testing::TestRepo;

    /// A random history: per commit its time (often tied) and parents among earlier
    /// commits, none making a root; then the commits branches point at.
    type Shape = (Vec<(u8, Vec<Index>)>, Vec<Index>, bool);

    fn shape() -> impl Strategy<Value = Shape> {
        (
            prop::collection::vec((0u8..4, prop::collection::vec(any::<Index>(), 0..4)), 1..30),
            prop::collection::vec(any::<Index>(), 1..4),
            any::<bool>(),
        )
    }

    fn build((commits, tips, commit_graph): &Shape) -> TestRepo {
        let repo = TestRepo::init();
        let mut stream = String::new();
        for (i, (time, parents)) in commits.iter().enumerate() {
            let mut ps: Vec<usize> = if i == 0 {
                Vec::new()
            } else {
                parents.iter().map(|p| p.index(i)).collect()
            };
            ps.dedup();
            let mut seen = HashSet::new();
            ps.retain(|p| seen.insert(*p));
            stream += &format!(
                "reset refs/heads/tmp\ncommit refs/heads/tmp\nmark :{}\ncommitter t <t@t.invalid> {} +0000\ndata 1\nx\n",
                i + 1,
                1_700_000_000 + i64::from(*time)
            );
            for (k, p) in ps.iter().enumerate() {
                stream += &format!("{} :{}\n", if k == 0 { "from" } else { "merge" }, p + 1);
            }
            stream += "\n";
        }
        for (k, tip) in tips.iter().enumerate() {
            let name = if k == 0 {
                "main".to_owned()
            } else {
                format!("b{k}")
            };
            stream += &format!(
                "reset refs/heads/{name}\nfrom :{}\n\n",
                tip.index(commits.len()) + 1
            );
        }
        let mut child = Command::new("git")
            .args(["fast-import", "--quiet"])
            .current_dir(repo.path())
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stream.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success());
        if *commit_graph {
            repo.git(&["commit-graph", "write", "--reachable"]);
        }
        repo
    }

    /// The order gix's own topo walk gives, as the graph used to be built.
    fn gix_order(repo: &Repo, order: GraphOrder) -> Vec<ObjectId> {
        let repo = repo.gix();
        let (tips, _) = tips(&repo).unwrap();
        topo::Builder::from_iters(&repo.objects, tips, None::<Vec<ObjectId>>)
            .sorting(match order {
                GraphOrder::Ancestor => topo::Sorting::TopoOrder,
                GraphOrder::Date => topo::Sorting::DateOrder,
            })
            .with_commit_graph(repo.commit_graph_if_enabled().unwrap())
            .build()
            .unwrap()
            .map(|info| info.unwrap().id)
            .collect()
    }

    fn rows(t: &Topology) -> Vec<(ObjectId, Vec<u32>, Vec<RefLabel>)> {
        (0..t.len())
            .map(|r| (t.id(r), t.parents(r).to_vec(), t.labels(r).to_vec()))
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn sorts_like_gix_and_reorders_like_a_fresh_walk(shape in shape()) {
            let test_repo = build(&shape);
            let repo = crate::repo::open(test_repo.path()).unwrap();
            for (order, other) in [(GraphOrder::Date, GraphOrder::Ancestor), (GraphOrder::Ancestor, GraphOrder::Date)] {
                let walked = Topology::walk(&repo, false, order).unwrap();
                let walked_ids: Vec<ObjectId> = (0..walked.len()).map(|r| walked.id(r)).collect();
                prop_assert_eq!(&walked_ids, &gix_order(&repo, order));
                let reordered = walked.reorder(other);
                prop_assert_eq!(reordered.order(), other);
                prop_assert_eq!(rows(&reordered), rows(&Topology::walk(&repo, false, other).unwrap()));
            }
        }
    }
}
