use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gix::ObjectId;
use gix::revision::walk::Sorting;
use serde::Serialize;

use super::{GraphOrder, Stroke};
use crate::repo::{Error, Repo, read_err, shallow_commits};

const MAX_INCREMENTAL_COMMITS: usize = 2000;

/// A ref pointing at a commit, as drawn on its graph row.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, specta::Type)]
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
    commit_labels: HashMap<u32, Vec<RefLabel>>,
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
    /// Ordered stash commit OIDs at walk time, so `refresh` spots stash changes.
    stash_refs: Vec<ObjectId>,
    /// Active agent proposal rows (`row -> proposal_id`), spliced above their base commit.
    proposals: HashMap<u32, String>,
    /// Ordered proposal `(id, commit_oid)` pairs at walk time, so `refresh` spots proposal changes.
    proposal_refs: Vec<(String, ObjectId)>,
    /// What the walk read, so [`Topology::reorder`] sorts again without walking.
    history: Arc<History>,
}

pub(crate) enum TopologyUpdate {
    Unchanged,
    LabelsOnly(Topology),
    Incremental(Topology),
    Full(Topology),
}

/// Every commit the walk reached, by index, in no particular order.
#[derive(Default, Clone)]
struct History {
    ids: Vec<ObjectId>,
    index_of: HashMap<ObjectId, u32>,
    parent_start: Vec<u32>,
    /// Parent indices, first parent first; none for a commit a shallow clone was cut at.
    parents: Vec<u32>,
    /// Committer time, seconds.
    times: Vec<i64>,
    /// The refs' commits, deduplicated, in the order the refs were read.
    tips: Vec<u32>,
    maximal_tips: Vec<ObjectId>,
    /// Stash and proposal rows: proposals first, then stashes, each above its base commit
    /// (on top without one).
    extras: Vec<(ObjectId, Option<u32>, ExtraRow)>,
    /// The commit the working-copy row sits on.
    wip_parent: Option<u32>,
    /// Where a shallow clone was cut: deepening it moves these and no ref.
    shallow: Vec<ObjectId>,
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
    pub(crate) fn refresh(
        &self,
        repo: &Repo,
        wip: bool,
        order: GraphOrder,
    ) -> Result<TopologyUpdate, Error> {
        let stash_list = repo.stashes()?;
        let active_proposals = crate::proposals::active_proposal_refs(repo)?;
        let gix_repo = repo.gix();
        let (new_tips, labels_by_id) = tips(&gix_repo)?;
        let new_refs = snapshot(&labels_by_id);
        let stash_refs: Vec<ObjectId> = stash_list
            .iter()
            .filter_map(|s| ObjectId::from_hex(s.id.as_bytes()).ok())
            .collect();
        let proposal_refs: Vec<(String, ObjectId)> = active_proposals
            .iter()
            .map(|(id, oid, _)| (id.clone(), *oid))
            .collect();

        let shallow = shallow_commits(&gix_repo)?;
        let same_cut = shallow == self.history.shallow;

        if wip == self.asked_wip
            && order == self.order
            && new_refs == self.refs
            && stash_refs == self.stash_refs
            && proposal_refs == self.proposal_refs
            && same_cut
        {
            return Ok(TopologyUpdate::Unchanged);
        }

        if self.history.ids.is_empty() || new_tips.is_empty() || !shallow.is_empty() || !same_cut {
            return Ok(TopologyUpdate::Full(Self::walk(repo, wip, order)?));
        }

        let mut queue = VecDeque::new();
        let mut queued_new: HashSet<ObjectId> = HashSet::new();
        let mut visited_order: Vec<(ObjectId, Vec<ObjectId>, i64)> = Vec::new();
        let mut reached_old: HashSet<ObjectId> = HashSet::new();
        for &t in &new_tips {
            if self.history.index_of.contains_key(&t) {
                continue;
            }
            if queued_new.insert(t) {
                queue.push_back(t);
            }
        }

        while let Some(id) = queue.pop_front() {
            if visited_order.len() >= MAX_INCREMENTAL_COMMITS {
                return Ok(TopologyUpdate::Full(Self::walk(repo, wip, order)?));
            }
            let Ok(commit) = gix_repo.find_commit(id) else {
                return Ok(TopologyUpdate::Full(Self::walk(repo, wip, order)?));
            };
            let parent_ids: Vec<ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();
            let time = commit.time().map_or(0, |t| t.seconds);
            visited_order.push((id, parent_ids.clone(), time));
            for p in parent_ids {
                if self.history.index_of.contains_key(&p) {
                    reached_old.insert(p);
                } else if queued_new.insert(p) {
                    queue.push_back(p);
                }
            }
        }

        let new_tips_set: HashSet<ObjectId> = new_tips.iter().copied().collect();
        if !self
            .history
            .maximal_tips
            .iter()
            .all(|m| new_tips_set.contains(m) || reached_old.contains(m))
        {
            return Ok(TopologyUpdate::Full(Self::walk(repo, wip, order)?));
        }

        let wip_parent_oid = if wip {
            gix_repo.head_id().ok().map(gix::Id::detach)
        } else {
            None
        };

        if visited_order.is_empty()
            && order == self.order
            && stash_refs == self.stash_refs
            && proposal_refs == self.proposal_refs
        {
            let new_wip_parent =
                wip_parent_oid.and_then(|h| self.history.index_of.get(&h).copied());
            let old_max_set: HashSet<ObjectId> =
                self.history.maximal_tips.iter().copied().collect();
            let mut seen_max = HashSet::new();
            let new_max_ordered: Vec<ObjectId> = new_tips
                .iter()
                .copied()
                .filter(|id| old_max_set.contains(id) && seen_max.insert(*id))
                .collect();
            if wip == self.asked_wip
                && new_wip_parent == self.history.wip_parent
                && new_max_ordered == self.history.maximal_tips
            {
                let commit_labels = build_commit_labels(labels_by_id, &self.history.index_of);
                return Ok(TopologyUpdate::LabelsOnly(
                    self.with_updated_labels(commit_labels, new_refs),
                ));
            }
            if wip != self.asked_wip && new_max_ordered == self.history.maximal_tips {
                let commit_labels = build_commit_labels(labels_by_id, &self.history.index_of);
                return Ok(TopologyUpdate::Incremental(self.with_toggled_wip(
                    wip,
                    new_wip_parent,
                    commit_labels,
                    new_refs,
                )));
            }
        }

        let mut history = (*self.history).clone();
        history.ids.reserve(visited_order.len());
        history.times.reserve(visited_order.len());
        history.parent_start.reserve(visited_order.len());
        for &(id, _, time) in &visited_order {
            let idx = to_u32(history.ids.len());
            history.index_of.insert(id, idx);
            history.ids.push(id);
            history.times.push(time);
        }
        for (_, parent_ids, _) in visited_order {
            history.parents.extend(
                parent_ids
                    .iter()
                    .filter_map(|p| history.index_of.get(p).copied()),
            );
            history.parent_start.push(to_u32(history.parents.len()));
        }

        let mut seen = HashSet::new();
        history.tips = new_tips
            .iter()
            .filter(|t| seen.insert(**t))
            .filter_map(|t| history.index_of.get(t).copied())
            .collect();
        history.maximal_tips = compute_maximal_tips(&history);
        history.wip_parent = wip_parent_oid.and_then(|h| history.index_of.get(&h).copied());
        history.extras.clear();
        populate_extras(&mut history, &active_proposals, &stash_list);
        let commit_labels = build_commit_labels(labels_by_id, &history.index_of);

        let mut topology = Self::assemble(Arc::new(history), order, self.hash);
        topology.commit_labels = commit_labels;
        topology.asked_wip = wip;
        topology.refs = new_refs;
        topology.stash_refs = stash_refs;
        topology.proposal_refs = proposal_refs;
        Ok(TopologyUpdate::Incremental(topology))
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
        let head = repo.head_id().ok().map(gix::Id::detach);
        let refs = snapshot(&labels_by_id);

        let shallow = shallow_commits(&repo)?;
        // Any order serves: `History::sorted` puts the commits in `order` afterwards.
        let walk = repo
            .rev_walk(tips.iter().copied())
            .sorting(Sorting::TopoOrder)
            .all()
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
            shallow,
            ..History::default()
        };
        for (id, parent_ids, time) in walked {
            history.parent_start.push(to_u32(history.parents.len()));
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
        history.maximal_tips = compute_maximal_tips(&history);
        let commit_labels = build_commit_labels(labels_by_id, &history.index_of);
        history.wip_parent = head
            .filter(|_| wip)
            .and_then(|h| history.index_of.get(&h).copied());

        let mut stash_refs = Vec::with_capacity(stash_list.len());
        let mut proposal_refs = Vec::with_capacity(active_proposals.len());
        for (id, commit_oid, _) in &active_proposals {
            proposal_refs.push((id.clone(), *commit_oid));
        }
        for s in &stash_list {
            if let Ok(oid) = ObjectId::from_hex(s.id.as_bytes()) {
                stash_refs.push(oid);
            }
        }
        populate_extras(&mut history, &active_proposals, &stash_list);

        let mut topology = Self::assemble(Arc::new(history), order, repo.object_hash());
        topology.commit_labels = commit_labels;
        topology.asked_wip = wip;
        topology.refs = refs;
        topology.stash_refs = stash_refs;
        topology.proposal_refs = proposal_refs;
        Ok(topology)
    }

    /// The same history in `order`, without walking it again. Drops a history plan's ghosts.
    pub fn reorder(&self, order: GraphOrder) -> Self {
        let mut topology = Self::assemble(self.history.clone(), order, self.hash);
        topology.commit_labels = self.commit_labels.clone();
        topology.asked_wip = self.asked_wip;
        topology.refs = self.refs.clone();
        topology.stash_refs = self.stash_refs.clone();
        topology.proposal_refs = self.proposal_refs.clone();
        topology
    }

    fn with_toggled_wip(
        &self,
        asked_wip: bool,
        new_wip_parent: Option<u32>,
        commit_labels: HashMap<u32, Vec<RefLabel>>,
        refs: RefSnapshot,
    ) -> Self {
        let mut history = (*self.history).clone();
        history.wip_parent = new_wip_parent;
        let has_wip = new_wip_parent.is_some();
        if has_wip == self.wip {
            let mut out = self.with_updated_labels(commit_labels, refs);
            out.asked_wip = asked_wip;
            out.history = Arc::new(history);
            if has_wip {
                let parent_row =
                    new_wip_parent.and_then(|c| out.commit_to_row.get(c as usize).copied());
                let end = out.parent_start.get(1).copied().unwrap_or(0) as usize;
                let mut parents = Vec::with_capacity(out.parents.len());
                if let Some(p) = parent_row {
                    parents.push(p);
                }
                parents.extend_from_slice(&out.parents[end..]);
                let delta = (parents.len() as isize) - (end as isize);
                for slot in out.parent_start.iter_mut().skip(1) {
                    *slot = (*slot as isize + delta) as u32;
                }
                out.parents = parents;
            }
            return out;
        }
        let mut out = Self::assemble(Arc::new(history), self.order, self.hash);
        out.commit_labels = commit_labels;
        out.asked_wip = asked_wip;
        out.refs = refs;
        out.stash_refs = self.stash_refs.clone();
        out.proposal_refs = self.proposal_refs.clone();
        out
    }

    fn with_updated_labels(
        &self,
        commit_labels: HashMap<u32, Vec<RefLabel>>,
        refs: RefSnapshot,
    ) -> Self {
        Self {
            row_source: self.row_source.clone(),
            commit_to_row: self.commit_to_row.clone(),
            hash: self.hash,
            parent_start: self.parent_start.clone(),
            parents: self.parents.clone(),
            commit_labels,
            extra_labels: self.extra_labels.clone(),
            wip: self.wip,
            asked_wip: self.asked_wip,
            order: self.order,
            refs,
            strokes: self.strokes.clone(),
            ghosts: self.ghosts.clone(),
            stashes: self.stashes.clone(),
            stash_refs: self.stash_refs.clone(),
            proposals: self.proposals.clone(),
            proposal_refs: self.proposal_refs.clone(),
            history: self.history.clone(),
        }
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
            commit_labels: HashMap::new(),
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
            RowSource::Commit(c) => self.commit_labels.get(&c).map_or(&[], Vec::as_slice),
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

    /// The row of commit `id`, a stash's or proposal's included, if it is in the graph.
    pub fn row_of(&self, id: ObjectId) -> Option<usize> {
        match self.history.index_of.get(&id) {
            Some(&c) => self.commit_to_row.get(c as usize).map(|&r| r as usize),
            None => self
                .stashes
                .keys()
                .chain(self.proposals.keys())
                .map(|&row| row as usize)
                .find(|&row| self.id(row) == id),
        }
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
            commit_labels: self.commit_labels.clone(),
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
            commit_labels: HashMap::new(),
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

fn compute_maximal_tips(history: &History) -> Vec<ObjectId> {
    let mut has_child = vec![false; history.ids.len()];
    for &p in &history.parents {
        has_child[p as usize] = true;
    }
    history
        .tips
        .iter()
        .copied()
        .filter(|&t| !has_child[t as usize])
        .map(|t| history.ids[t as usize])
        .collect()
}

fn build_commit_labels(
    labels_by_id: HashMap<ObjectId, Vec<RefLabel>>,
    index_of: &HashMap<ObjectId, u32>,
) -> HashMap<u32, Vec<RefLabel>> {
    labels_by_id
        .into_iter()
        .filter_map(|(id, mut labels)| {
            labels.sort_by_key(label_order);
            index_of.get(&id).map(|&i| (i, labels))
        })
        .collect()
}

fn populate_extras(
    history: &mut History,
    active_proposals: &[(String, ObjectId, ObjectId)],
    stash_list: &[crate::stash::StashEntry],
) {
    for (pid, commit_oid, base_oid) in active_proposals {
        let base = history.index_of.get(base_oid).copied();
        history
            .extras
            .push((*commit_oid, base, ExtraRow::Proposal(pid.clone())));
    }
    for s in stash_list {
        let Ok(oid) = ObjectId::from_hex(s.id.as_bytes()) else {
            continue;
        };
        let base = ObjectId::from_hex(s.parent_id.as_bytes())
            .ok()
            .and_then(|p| history.index_of.get(&p).copied());
        history.extras.push((oid, base, ExtraRow::Stash(s.index)));
    }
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

    use gix::traverse::commit::topo;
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

    #[derive(Debug, PartialEq, Eq)]
    struct FullRow {
        id: ObjectId,
        parents: Vec<u32>,
        labels: Vec<RefLabel>,
        stroke: Stroke,
        stash: Option<usize>,
        proposal: Option<String>,
        layout: crate::graph::RowLayout,
    }

    fn full_rows(t: &Topology) -> Vec<FullRow> {
        let layout = crate::graph::Layout::build(t);
        let row_layouts = layout.rows(t, 0, t.len());
        (0..t.len())
            .zip(row_layouts)
            .map(|(r, rl)| FullRow {
                id: t.id(r),
                parents: t.parents(r).to_vec(),
                labels: t.labels(r).to_vec(),
                stroke: t.stroke(r),
                stash: t.stash(r),
                proposal: t.proposal(r).map(str::to_owned),
                layout: rl,
            })
            .collect()
    }

    fn assert_matches_fresh_walk(t: &Topology, r: &Repo, wip: bool, order: GraphOrder) {
        let expected = Topology::walk(r, wip, order).unwrap();
        assert_eq!(full_rows(t), full_rows(&expected));
    }

    #[test]
    fn incremental_refresh_handles_unchanged_labels_incremental_and_full_fallbacks() {
        let test = TestRepo::init();
        test.write("a.txt", "1\n").commit_all("c1");
        test.write("a.txt", "2\n").commit_all("c2");
        let r = crate::repo::open(test.path()).unwrap();

        let mut topo = Topology::walk(&r, false, GraphOrder::Date).unwrap();

        // 1. Unchanged
        assert!(matches!(
            topo.refresh(&r, false, GraphOrder::Date).unwrap(),
            TopologyUpdate::Unchanged
        ));

        // 2. LabelsOnly: create branch on current tip, create/delete tag, delete branch
        test.git(&["branch", "side"]);
        let TopologyUpdate::LabelsOnly(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected LabelsOnly on same-tip branch create");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        test.git(&["tag", "v1"]);
        let TopologyUpdate::LabelsOnly(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected LabelsOnly on tag create");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        test.git(&["tag", "-d", "v1"]);
        let TopologyUpdate::LabelsOnly(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected LabelsOnly on tag delete");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        // 3. Incremental: WIP toggles, new commit on main, commit on side, merge commit, stash
        let TopologyUpdate::Incremental(next) = topo.refresh(&r, true, GraphOrder::Date).unwrap()
        else {
            panic!("expected Incremental on WIP enable");
        };
        assert_matches_fresh_walk(&next, &r, true, GraphOrder::Date);
        topo = next;

        test.git(&["checkout", "-q", "side"]);
        let TopologyUpdate::Incremental(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected Incremental on clean checkout + WIP off");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        test.write("side.txt", "s\n").commit_all("side c3");
        let TopologyUpdate::Incremental(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected Incremental on side commit");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        // Clean checkout between existing maximal tips without changing tip order: LabelsOnly or Incremental both match fresh walk.
        test.git(&["checkout", "-q", "main"]);
        let updated = topo.refresh(&r, false, GraphOrder::Date).unwrap();
        let next = match updated {
            TopologyUpdate::LabelsOnly(t) | TopologyUpdate::Incremental(t) => t,
            other => panic!(
                "unexpected update variant: {}",
                matches!(other, TopologyUpdate::Unchanged)
            ),
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        test.write("main.txt", "m\n").commit_all("main c4");
        let TopologyUpdate::Incremental(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected Incremental on main commit");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        test.git(&["merge", "--no-edit", "side"]);
        let TopologyUpdate::Incremental(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected Incremental on merge commit");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        // Delete merged branch `side` (no maximal tip lost): LabelsOnly!
        test.git(&["branch", "-d", "side"]);
        let TopologyUpdate::LabelsOnly(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected LabelsOnly when deleting merged branch");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        // Stash add & drop: Incremental!
        test.write("stash.txt", "dirty\n");
        test.git(&["add", "stash.txt"]);
        test.git(&["stash", "push", "-m", "wip"]);
        let TopologyUpdate::Incremental(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected Incremental on stash push");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        test.git(&["stash", "drop"]);
        let TopologyUpdate::Incremental(next) = topo.refresh(&r, false, GraphOrder::Date).unwrap()
        else {
            panic!("expected Incremental on stash drop");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Date);
        topo = next;

        // Order change: Incremental (re-sorted without walking)!
        let TopologyUpdate::Incremental(next) =
            topo.refresh(&r, false, GraphOrder::Ancestor).unwrap()
        else {
            panic!("expected Incremental on order change");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Ancestor);
        topo = next;

        // 4. Full fallback: amend / reset --hard drops maximal tip, unmerged branch delete drops maximal tip.
        test.write("amend.txt", "x\n").commit_all("to-amend");
        let TopologyUpdate::Incremental(next) =
            topo.refresh(&r, false, GraphOrder::Ancestor).unwrap()
        else {
            panic!("expected Incremental before amend");
        };
        topo = next;

        test.git(&["commit", "--amend", "-m", "amended"]);
        let TopologyUpdate::Full(next) = topo.refresh(&r, false, GraphOrder::Ancestor).unwrap()
        else {
            panic!("expected Full fallback on commit --amend");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Ancestor);
        topo = next;

        test.git(&["checkout", "-q", "-b", "unmerged", "HEAD~1"]);
        test.write("u.txt", "u\n").commit_all("unmerged commit");
        let TopologyUpdate::Incremental(next) =
            topo.refresh(&r, false, GraphOrder::Ancestor).unwrap()
        else {
            panic!("expected Incremental before unmerged delete");
        };
        topo = next;

        test.git(&["checkout", "-q", "main"]);
        let _ = topo.refresh(&r, false, GraphOrder::Ancestor).unwrap();
        topo = Topology::walk(&r, false, GraphOrder::Ancestor).unwrap();
        test.git(&["branch", "-D", "unmerged"]);
        let TopologyUpdate::Full(next) = topo.refresh(&r, false, GraphOrder::Ancestor).unwrap()
        else {
            panic!("expected Full fallback on unmerged branch delete");
        };
        assert_matches_fresh_walk(&next, &r, false, GraphOrder::Ancestor);
    }
}
