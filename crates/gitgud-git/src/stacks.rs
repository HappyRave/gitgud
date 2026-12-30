use std::collections::{HashMap, HashSet};

use gix::ObjectId;
use serde::Serialize;

use crate::branches::{LocalBranch, count_only_in, local_branches, reject_option_like};
use crate::cli::GitCli;
use crate::rebase::RebaseOutcome;
use crate::repo::{Error, Repo, read_err};
use crate::sync::lock;

const TRUNK_CANDIDATES: &[&str] = &["main", "master", "develop", "trunk"];
const MAX_REFLOG_ENTRIES: usize = 32;

/// One branch level inside a stacked branch chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StackLevel {
    pub branch: String,
    pub base: String,
    pub commits: u32,
    pub current: bool,
    pub needs_restack: bool,
    pub pr_url: Option<String>,
    /// Where this level's own commits start: the tip `base` had when it was built on.
    #[serde(skip)]
    own_base: ObjectId,
}

/// A chain of dependent branches rooted on the repository trunk branch (depth >= 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BranchStack {
    pub root: String,
    pub levels: Vec<StackLevel>,
}

#[derive(Default, Clone)]
struct StacksCache(Option<(u64, Vec<BranchStack>)>);

impl Repo {
    /// Detects stacked local branch chains (depth >= 2) rooted on the trunk branch.
    ///
    /// # Errors
    /// [`Error::Read`] when refs or commit history cannot be read.
    pub fn branch_stacks(&self) -> Result<Vec<BranchStack>, Error> {
        // Many history walks per pair of branches; asked after every refresh, while
        // the refs seldom move.
        let key = self.refs_key();
        let slot = self.caches.get_carry::<StacksCache>(false);
        if let Some((k, stacks)) = lock(&slot).0.as_ref()
            && *k == key
        {
            return Ok(stacks.clone());
        }
        let stacks = self.find_stacks()?;
        lock(&slot).0 = Some((key, stacks.clone()));
        Ok(stacks)
    }

    fn find_stacks(&self) -> Result<Vec<BranchStack>, Error> {
        let gix_repo = self.gix();
        let current = gix_repo.head_name().map_err(read_err)?;
        let branches = local_branches(&gix_repo)?;

        let Some(trunk_idx) = find_trunk_index(&gix_repo, &branches) else {
            return Ok(Vec::new());
        };
        let trunk = &branches[trunk_idx];

        let mut active: Vec<&LocalBranch> = Vec::new();
        let mut has_latest_trunk: HashMap<&str, bool> = HashMap::new();
        for (idx, b) in branches.iter().enumerate() {
            if idx == trunk_idx || b.tip == trunk.tip {
                continue;
            }
            if let Some(on_latest_trunk) = trunk_relation(&gix_repo, b.tip, trunk.tip) {
                has_latest_trunk.insert(b.name.as_str(), on_latest_trunk);
                active.push(b);
            }
        }
        if active.len() < 2 {
            return Ok(Vec::new());
        }

        active.sort_by(|a, b| a.name.cmp(&b.name));
        let by_name: HashMap<&str, &LocalBranch> =
            active.iter().map(|b| (b.name.as_str(), *b)).collect();
        let mut above_trunk: HashMap<&str, HashSet<ObjectId>> =
            HashMap::with_capacity(active.len());
        for b in &active {
            above_trunk.insert(b.name.as_str(), commits_above(&gix_repo, b.tip, trunk.tip)?);
        }
        let mut parent_of: HashMap<String, (String, ObjectId)> = HashMap::new();
        let reflogs: HashMap<&str, Vec<ReflogLine>> = active
            .iter()
            .map(|b| (b.name.as_str(), read_branch_reflog(&gix_repo, &b.name)))
            .collect();

        for b in &active {
            let b_commits = &above_trunk[b.name.as_str()];
            let mut best: Option<(String, u32, ObjectId)> = None;
            for p in &active {
                if p.name == b.name || p.tip == b.tip {
                    continue;
                }
                if b_commits.contains(&p.tip) {
                    let dist = count_only_in(&gix_repo, b.tip, p.tip)?;
                    if dist > 0 && best.as_ref().is_none_or(|(_, d, _)| dist < *d) {
                        best = Some((p.name.clone(), dist, p.tip));
                    }
                }
            }

            if best.is_none()
                && let Some(origin_name) = reflogs
                    .get(b.name.as_str())
                    .and_then(|log| created_from_branch(log))
                && let Some(p) = by_name.get(origin_name)
                && p.tip == b.tip
                && p.name != b.name
                && parent_of
                    .get(&p.name)
                    .is_none_or(|(grand, _)| grand != &b.name)
            {
                best = Some((p.name.clone(), 0, p.tip));
            }

            if best.is_none() {
                for p in &active {
                    if p.name == b.name || p.tip == b.tip {
                        continue;
                    }
                    if above_trunk[p.name.as_str()].contains(&b.tip) {
                        continue;
                    }
                    for old_oid in historical_tips(&reflogs[p.name.as_str()]) {
                        if old_oid == trunk.tip || old_oid.is_null() {
                            continue;
                        }
                        if b_commits.contains(&old_oid) {
                            let dist = count_only_in(&gix_repo, b.tip, old_oid)?;
                            if best.as_ref().is_none_or(|(_, d, _)| dist < *d) {
                                best = Some((p.name.clone(), dist, old_oid));
                            }
                        }
                    }
                }
            }

            let chosen = best.filter(|(pname, _, _)| !creates_cycle(&parent_of, &b.name, pname));
            let (parent_name, base_oid) = match chosen {
                Some((name, _, base_oid)) => (name, base_oid),
                None => (trunk.name.clone(), trunk.tip),
            };
            parent_of.insert(b.name.clone(), (parent_name, base_oid));
        }

        let mut children: HashMap<String, Vec<(String, ObjectId)>> = HashMap::new();
        for (branch_name, (parent_name, base_oid)) in parent_of {
            children
                .entry(parent_name)
                .or_default()
                .push((branch_name, base_oid));
        }
        for list in children.values_mut() {
            list.sort_by(|a, b| a.0.cmp(&b.0));
        }

        let mut chains: Vec<Vec<(String, String, ObjectId)>> = Vec::new();
        let mut path: Vec<(String, String, ObjectId)> = Vec::new();
        let mut seen_nodes: HashSet<String> = HashSet::new();
        collect_chains(
            &trunk.name,
            &children,
            &mut seen_nodes,
            &mut path,
            &mut chains,
        );

        let mut stacks = Vec::new();
        for chain in chains {
            if chain.len() < 2 {
                continue;
            }
            let mut levels = Vec::with_capacity(chain.len());
            let mut prev_needs_restack = false;
            for (branch_name, base_name, effective_base) in chain {
                let b_tip = by_name[branch_name.as_str()];
                let base_tip = if base_name == trunk.name {
                    trunk.tip
                } else {
                    by_name[base_name.as_str()].tip
                };
                let commits = count_only_in(&gix_repo, b_tip.tip, effective_base)?;
                let direct_stale = if base_name == trunk.name {
                    !has_latest_trunk[branch_name.as_str()]
                } else {
                    !above_trunk[branch_name.as_str()].contains(&base_tip)
                };
                let needs_restack = direct_stale || prev_needs_restack;
                prev_needs_restack = needs_restack;
                let pr_url = self.pr_url_with_base(&branch_name, Some(&base_name))?;
                levels.push(StackLevel {
                    branch: branch_name,
                    base: base_name,
                    commits,
                    current: current.as_ref() == Some(&b_tip.full),
                    needs_restack,
                    pr_url,
                    own_base: effective_base,
                });
            }
            stacks.push(BranchStack {
                root: trunk.name.clone(),
                levels,
            });
        }
        Ok(stacks)
    }

    /// Files `restack` of `top_branch` onto `onto` can modify.
    ///
    /// # Errors
    /// [`Error::Command`] when git fails to diff refs.
    pub fn restack_paths(
        &self,
        git: &GitCli,
        top_branch: &str,
        onto: &str,
    ) -> Result<Vec<String>, Error> {
        let top_branch = reject_option_like(top_branch, "branch")?;
        let onto = reject_option_like(onto, "onto")?;
        let mut paths = self.paths_between(git, "HEAD", top_branch)?;
        for level in self.levels_up_to(top_branch)? {
            paths.extend(self.paths_between(git, &level.branch, onto)?);
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Replays each level's own commits of the stack ending at `top_branch` onto `onto`, one
    /// level on top of the other, moving every branch.
    ///
    /// # Errors
    /// [`Error::Refused`] if an operation is already in progress or `top_branch` is in no
    /// stack, or [`Error::Command`] on failure.
    pub fn restack(
        &self,
        git: &GitCli,
        top_branch: &str,
        onto: &str,
    ) -> Result<RebaseOutcome, Error> {
        self.ensure_idle()?;
        let top_branch = reject_option_like(top_branch, "branch")?;
        let onto = reject_option_like(onto, "onto")?;
        let onto_oid = self.resolve_commit(git, onto)?;
        let mut todo = String::new();
        for level in self.levels_up_to(top_branch)? {
            let own = git.run(
                self.root(),
                &[
                    "rev-list",
                    "--reverse",
                    "--topo-order",
                    "--no-merges",
                    &format!("refs/heads/{}", level.branch),
                    &format!("^{}", level.own_base),
                    &format!("^{onto_oid}"),
                    "--",
                ],
                None,
            )?;
            for id in own.lines() {
                todo.push_str(&format!("pick {id}\n"));
            }
            // git moves the top branch itself, as the one being rebased.
            if level.branch != top_branch {
                todo.push_str(&format!("update-ref refs/heads/{}\n", level.branch));
            }
        }
        self.forget_rebase()?;
        self.run_rebase(
            git,
            &[
                "rebase",
                "-i",
                "--no-autostash",
                "--no-autosquash",
                "--empty=drop",
                "--update-refs",
                "--onto",
                &onto_oid,
                &onto_oid,
                top_branch,
            ],
            Some((onto, &onto_oid)),
            Some(&todo),
        )
    }

    /// The levels of the stack `top_branch` is in, from the trunk up to it.
    fn levels_up_to(&self, top_branch: &str) -> Result<Vec<StackLevel>, Error> {
        self.branch_stacks()?
            .into_iter()
            .find_map(|mut stack| {
                let top = stack.levels.iter().position(|l| l.branch == top_branch)?;
                stack.levels.truncate(top + 1);
                Some(stack.levels)
            })
            .ok_or_else(|| Error::Refused(format!("{top_branch} is not in a stack any more")))
    }
}

fn find_trunk_index(repo: &gix::Repository, branches: &[LocalBranch]) -> Option<usize> {
    if let Ok(Some(origin_head)) = repo.try_find_reference("refs/remotes/origin/HEAD")
        && let gix::refs::TargetRef::Symbolic(target) = origin_head.target()
        && let Some(short) = target
            .as_bstr()
            .to_string()
            .strip_prefix("refs/remotes/origin/")
        && let Some(idx) = branches.iter().position(|b| b.name == short)
    {
        return Some(idx);
    }
    for candidate in TRUNK_CANDIDATES {
        if let Some(idx) = branches.iter().position(|b| b.name == *candidate) {
            return Some(idx);
        }
    }
    None
}

fn commits_above(
    repo: &gix::Repository,
    tip: ObjectId,
    trunk_tip: ObjectId,
) -> Result<HashSet<ObjectId>, Error> {
    let mut set = HashSet::new();
    for info in crate::repo::rev_walk_excluding(repo, tip, [trunk_tip])? {
        set.insert(info?.id);
    }
    Ok(set)
}

fn trunk_relation(
    repo: &gix::Repository,
    branch_tip: ObjectId,
    trunk_tip: ObjectId,
) -> Option<bool> {
    let mb = repo
        .merge_base(branch_tip, trunk_tip)
        .ok()
        .flatten()?
        .detach();
    (mb != branch_tip).then_some(mb == trunk_tip)
}

struct ReflogLine {
    old_oid: ObjectId,
    new_oid: ObjectId,
    message: String,
}

fn read_branch_reflog(repo: &gix::Repository, branch: &str) -> Vec<ReflogLine> {
    let Ok(bytes) = std::fs::read(repo.common_dir().join("logs/refs/heads").join(branch)) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .filter_map(|line| {
            let (meta, msg) = line.split_once('\t')?;
            let mut cols = meta.split_whitespace();
            let old_oid = ObjectId::from_hex(cols.next()?.as_bytes()).ok()?;
            let new_oid = ObjectId::from_hex(cols.next()?.as_bytes()).ok()?;
            Some(ReflogLine {
                old_oid,
                new_oid,
                message: msg.trim().to_owned(),
            })
        })
        .collect()
}

fn created_from_branch(log: &[ReflogLine]) -> Option<&str> {
    let first = log.first()?;
    let target = first.message.strip_prefix("branch: Created from ")?;
    Some(target.strip_prefix("refs/heads/").unwrap_or(target).trim())
}

fn historical_tips(log: &[ReflogLine]) -> impl Iterator<Item = ObjectId> + '_ {
    log.iter()
        .rev()
        .take(MAX_REFLOG_ENTRIES)
        .flat_map(|entry| [entry.old_oid, entry.new_oid])
}

fn creates_cycle(
    parent_of: &HashMap<String, (String, ObjectId)>,
    child: &str,
    candidate_parent: &str,
) -> bool {
    let mut cur = candidate_parent;
    let mut steps = 0usize;
    while let Some((next, _)) = parent_of.get(cur) {
        if next == child {
            return true;
        }
        steps += 1;
        if steps > parent_of.len() {
            return true;
        }
        cur = next.as_str();
    }
    false
}

fn collect_chains(
    parent: &str,
    children: &HashMap<String, Vec<(String, ObjectId)>>,
    seen: &mut HashSet<String>,
    path: &mut Vec<(String, String, ObjectId)>,
    out: &mut Vec<Vec<(String, String, ObjectId)>>,
) {
    let Some(kids) = children.get(parent) else {
        if !path.is_empty() {
            out.push(path.clone());
        }
        return;
    };
    if kids.is_empty() {
        if !path.is_empty() {
            out.push(path.clone());
        }
        return;
    }
    for (kid, base_oid) in kids {
        if !seen.insert(kid.clone()) {
            continue;
        }
        path.push((kid.clone(), parent.to_owned(), *base_oid));
        collect_chains(kid, children, seen, path, out);
        path.pop();
        seen.remove(kid);
    }
}
