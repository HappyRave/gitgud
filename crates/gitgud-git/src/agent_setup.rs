use std::fs;
use std::path::Path;
use std::str::FromStr;

use gix::ObjectId;
use serde::{Deserialize, Serialize};

use crate::atomic_file::write_atomic;
use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::proposals::{
    CreateProposalInput, ProposalStatus, ProposalSummary, TempIndexGuard, build_proposal_tree,
    commit_prepared_proposal, list_proposals, proposals_dir, reserve_proposal_id,
};
use crate::repo::{Error, Repo, read_err};

/// The coding agent instructions are written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AgentTarget {
    Claude,
    Codex,
    Cursor,
    Generic,
}

impl AgentTarget {
    /// Where its instructions go, from the repo's root.
    #[must_use]
    pub fn rel_path(self) -> &'static str {
        match self {
            Self::Claude => ".claude/skills/gitgud/SKILL.md",
            Self::Codex => ".codex/skills/gitgud/SKILL.md",
            Self::Cursor => ".cursor/rules/gitgud.mdc",
            Self::Generic => "GITGUD_AGENT.md",
        }
    }
}

impl FromStr for AgentTarget {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            "cursor" => Ok(Self::Cursor),
            "generic" => Ok(Self::Generic),
            _ => Err(format!(
                "unknown agent target {name}: expected claude, codex, cursor or generic"
            )),
        }
    }
}

/// Canonical instructions teaching external coding agents the safe gitgud proposal workflow.
#[must_use]
pub fn agent_setup_text() -> &'static str {
    "\
# gitgud Agent Workflow Instructions

Never commit, checkout, merge, rebase, or push directly with `git` when working in a `gitgud` repository.
Instead, stage and propose changes cleanly for human review inside gitgud:

1. Inspect status & stable hunk IDs: `gitgud-cli status --json` (or MCP `status`).
2. Propose logical commits without modifying the user's index:
   `gitgud-cli propose -m \"<commit message>\" --why \"<why & test evidence>\" --agent <name> --json`
3. Wait for human review feedback or approval:
   `gitgud-cli proposal <id> --wait --json` (or MCP `proposal_wait` / `proposal`).
   `approved` with `\"staged\": true` means the files are staged but not committed yet: the user commits them.
4. For Unity binary/LFS assets, acquire locks via `gitgud-cli locks lock <path>`.
"
}

const HOOK_COMMAND: &str = "gitgud-cli agent hook --event stop --agent claude --json";

/// JSON snippet for `.claude/settings.local.json` configuring the opt-in Stop hook helper.
#[must_use]
pub fn claude_stop_hook_snippet() -> serde_json::Value {
    serde_json::json!({
        "hooks": {
            "Stop": [
                {
                    "hooks": [
                        {
                            "type": "command",
                            "command": HOOK_COMMAND
                        }
                    ]
                }
            ]
        }
    })
}

fn contains_gitgud_hook(val: &serde_json::Value) -> bool {
    match val {
        serde_json::Value::String(s) => s.contains("gitgud-cli agent hook"),
        serde_json::Value::Array(arr) => arr.iter().any(contains_gitgud_hook),
        serde_json::Value::Object(map) => map.values().any(contains_gitgud_hook),
        _ => false,
    }
}

/// Idempotently writes or updates `.claude/settings.local.json` with gitgud's opt-in Stop hook.
///
/// # Errors
/// [`Error::Read`] if reading, parsing, or writing `.claude/settings.local.json` fails.
fn write_claude_stop_hook(repo_root: &Path) -> Result<String, Error> {
    let rel = ".claude/settings.local.json";
    let dest = repo_root.join(rel);

    let mut root = match fs::read_to_string(&dest) {
        Ok(raw) if !raw.trim().is_empty() => serde_json::from_str::<serde_json::Value>(&raw)
            .map_err(|e| Error::Read(format!("invalid JSON in {rel}: {e}")))?,
        Ok(_) => serde_json::json!({}),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(read_err(e)),
    };

    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| Error::Read(format!("{rel} must contain a JSON object")))?;
    let hooks_val = root_obj
        .entry("hooks")
        .or_insert_with(|| serde_json::json!({}));
    let hooks_obj = hooks_val
        .as_object_mut()
        .ok_or_else(|| Error::Read(format!("{rel} hooks field must be an object")))?;
    let stop_val = hooks_obj
        .entry("Stop")
        .or_insert_with(|| serde_json::json!([]));
    let stop_arr = stop_val
        .as_array_mut()
        .ok_or_else(|| Error::Read(format!("{rel} hooks.Stop must be an array")))?;

    if !stop_arr.iter().any(contains_gitgud_hook) {
        stop_arr.push(serde_json::json!({
            "hooks": [{ "type": "command", "command": HOOK_COMMAND }]
        }));
    }

    let rendered = serde_json::to_string_pretty(&root).map_err(read_err)?;
    write_atomic(&dest, format!("{rendered}\n").as_bytes(), true).map_err(read_err)?;
    Ok(rel.to_owned())
}

/// Creates a WIP proposal for uncommitted changes unless the worktree is clean or an active
/// `Pending` proposal from `agent` already captures the exact same tree state.
///
/// # Errors
/// [`Error::Read`] or [`Error::Command`] on git failure.
pub fn run_agent_hook(
    repo: &Repo,
    git: &GitCli,
    agent: &str,
    message: Option<&str>,
) -> Result<Option<ProposalSummary>, Error> {
    let agent = agent.trim();
    let agent = if agent.is_empty() { "agent" } else { agent };
    let status = repo.status()?;
    if status.entries.is_empty() {
        return Ok(None);
    }

    let now = now_secs();
    let prop_dir = proposals_dir(repo);
    fs::create_dir_all(&prop_dir).map_err(read_err)?;
    let (id, reservation) = reserve_proposal_id(repo, now)?;
    let tmp_idx = prop_dir.join(format!("tmp-{id}.index"));
    let _guard = TempIndexGuard::new(tmp_idx.clone());

    let input = CreateProposalInput {
        message: String::new(),
        why: Some("Auto-proposed via gitgud agent Stop hook".into()),
        agent: Some(agent.to_owned()),
        paths: Vec::new(),
        hunk_ids: Vec::new(),
    };
    let prepared = build_proposal_tree(repo, git, &status, &input, &tmp_idx)?;
    let Ok(tid) = ObjectId::from_hex(prepared.tree_oid.as_bytes()) else {
        return Ok(None);
    };
    if prepared.head_tree_id == Some(tid) {
        return Ok(None);
    }

    let gix_repo = repo.gix();
    let already_pending = list_proposals(repo)?.into_iter().any(|p| {
        p.status == ProposalStatus::Pending
            && p.agent == agent
            && ObjectId::from_hex(p.commit_id.as_bytes())
                .ok()
                .and_then(|cid| gix_repo.find_commit(cid).ok())
                .and_then(|c| c.tree_id().ok())
                .is_some_and(|existing_tid| existing_tid == tid)
    });
    if already_pending {
        return Ok(None);
    }

    let default_msg = format!("wip({agent}): auto-proposed session changes");
    let msg = message
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_msg)
        .to_owned();
    let final_input = CreateProposalInput {
        message: msg,
        ..input
    };
    let summary = commit_prepared_proposal(repo, git, &status, &id, now, &final_input, prepared)?;
    reservation.disarm();
    Ok(Some(summary))
}

/// Writes `target`'s instructions inside `repo_root` and, `with_hooks`, Claude's Stop hook
/// (other agents have none). Returns the hook file's relative path when it wrote one.
///
/// # Errors
/// [`Error::Read`] when a file can't be read or written.
pub fn write_agent_setup(
    repo_root: &Path,
    target: AgentTarget,
    with_hooks: bool,
) -> Result<Option<String>, Error> {
    let dest = repo_root.join(target.rel_path());
    write_atomic(&dest, agent_setup_text().as_bytes(), true).map_err(read_err)?;
    (with_hooks && target == AgentTarget::Claude)
        .then(|| write_claude_stop_hook(repo_root))
        .transpose()
}
