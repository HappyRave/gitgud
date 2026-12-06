use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitgud_core::cli::GitCli;
use gitgud_core::git;
use gitgud_core::graph::{Graph, GraphOrder};
use gitgud_core::launch;
use gitgud_core::lfs;
use gitgud_core::proposals::{
    CreateProposalInput, agent_status, create_proposal, get_proposal, list_proposals,
    wait_for_proposal_cancel, withdraw_proposal,
};
use gitgud_core::repo::{self, Repo};
use gitgud_core::worktree::Side;
use serde_json::{Value, json};

const MAX_CONCURRENT_TOOLS: usize = 16;

#[derive(Debug)]
struct JsonRpcReq {
    id: Option<Value>,
    method: String,
    params: Value,
}

/// The repository a server answers for, opened once: re-opening it and locating
/// git (a process) on every call made each tool call slow.
pub(crate) struct Ctx {
    repo: Repo,
    git: GitCli,
    /// The history graph `log` reads, built again only once refs or HEAD move.
    graph: Mutex<Option<Graph>>,
}

impl Ctx {
    pub(crate) fn open(repo_root: &Path) -> Result<Self, String> {
        Ok(Self {
            repo: repo::open(repo_root).map_err(|e| e.to_string())?,
            git: GitCli::new(&git::locate().map_err(|e| e.to_string())?),
            graph: Mutex::new(None),
        })
    }
}

struct WorkerGuard {
    active: Arc<AtomicUsize>,
    in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    key: Option<String>,
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::AcqRel);
        if let Some(key) = self.key.take() {
            let mut map = self
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.remove(&key);
        }
    }
}

fn id_key(id: &Value) -> String {
    serde_json::to_string(id).unwrap_or_default()
}

fn rpc_error(id: Value, code: i32, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() }
    })
}

/// Runs a line-delimited JSON-RPC 2.0 MCP stdio server against `repo_root`.
/// Exposes ONLY read + proposal + lock tools (no commit, checkout, merge, rebase, or push).
/// Each tool call runs on its own bounded worker thread, so a `proposal_wait` that blocks for
/// minutes doesn't stop `ping` or other calls from being answered.
pub fn serve_stdio(repo_root: &Path) -> Result<(), String> {
    let ctx = Arc::new(Ctx::open(repo_root)?);
    let out = Arc::new(Mutex::new(io::BufWriter::new(io::stdout())));
    let send = |out: &Mutex<io::BufWriter<io::Stdout>>, msg: &Value| -> Result<(), String> {
        let mut out = out
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        writeln!(out, "{msg}").map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())
    };
    let in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let active_workers = Arc::new(AtomicUsize::new(0));
    let shutdown = Arc::new(AtomicBool::new(false));

    std::thread::scope(|s| -> Result<(), String> {
        for line in io::stdin().lock().split(b'\n') {
            let line = line.map_err(|e| e.to_string())?;
            let Ok(text) = std::str::from_utf8(&line) else {
                send(
                    &out,
                    &rpc_error(Value::Null, -32700, "Parse error: invalid UTF-8"),
                )?;
                continue;
            };
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let req = match parse_request(trimmed) {
                Ok(r) => r,
                Err(err) => {
                    send(&out, &err)?;
                    continue;
                }
            };
            if req.method == "notifications/cancelled" {
                if let Some(rid) = req.params.get("requestId") {
                    let key = id_key(rid);
                    let map = in_flight
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(flag) = map.get(&key) {
                        flag.store(true, Ordering::Release);
                    }
                }
                continue;
            }
            if req.method == "tools/call" {
                let prev = active_workers.fetch_add(1, Ordering::AcqRel);
                if prev >= MAX_CONCURRENT_TOOLS {
                    active_workers.fetch_sub(1, Ordering::AcqRel);
                    if let Some(id) = req.id {
                        send(
                            &out,
                            &rpc_error(id, -32000, "Too many concurrent tool calls"),
                        )?;
                    }
                    continue;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                let key = req.id.as_ref().map(|id| {
                    let k = id_key(id);
                    let mut map = in_flight
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    map.insert(k.clone(), cancel.clone());
                    k
                });
                let guard = WorkerGuard {
                    active: active_workers.clone(),
                    in_flight: in_flight.clone(),
                    key,
                };
                let (ctx, out, shutdown) = (ctx.clone(), out.clone(), shutdown.clone());
                s.spawn(move || {
                    let _guard = guard;
                    if let Some(resp) = handle_request(&ctx, req, &cancel)
                        && !shutdown.load(Ordering::Acquire)
                        && let Err(e) = send(&out, &resp)
                    {
                        eprintln!("gitgud mcp: cannot answer: {e}");
                    }
                });
            } else if let Some(resp) = handle_request(&ctx, req, &AtomicBool::new(false)) {
                send(&out, &resp)?;
            }
        }
        shutdown.store(true, Ordering::Release);
        let map = in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for flag in map.values() {
            flag.store(true, Ordering::Release);
        }
        Ok(())
    })
}

/// A request, or the JSON-RPC error to answer when it isn't one.
fn parse_request(text: &str) -> Result<JsonRpcReq, Value> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| rpc_error(Value::Null, -32700, format!("Parse error: {e}")))?;
    let Some(obj) = value.as_object() else {
        return Err(rpc_error(
            Value::Null,
            -32600,
            "Invalid request: expected JSON object",
        ));
    };
    let id_for_error = obj.get("id").cloned().unwrap_or(Value::Null);
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(rpc_error(
            id_for_error,
            -32600,
            "Invalid request: jsonrpc must be \"2.0\"",
        ));
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return Err(rpc_error(
            id_for_error,
            -32600,
            "Invalid request: method must be a string",
        ));
    };
    let id = match obj.get("id") {
        None => None,
        Some(v @ (Value::Null | Value::String(_) | Value::Number(_))) => Some(v.clone()),
        Some(_) => {
            return Err(rpc_error(
                Value::Null,
                -32600,
                "Invalid request: invalid id type",
            ));
        }
    };
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    Ok(JsonRpcReq {
        id,
        method: method.to_owned(),
        params,
    })
}

fn handle_request(ctx: &Ctx, req: JsonRpcReq, cancel: &AtomicBool) -> Option<Value> {
    // Notifications have no `id`.
    let id = req.id?;

    let reply = match req.method.as_str() {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "gitgud-mcp", "version": env!("CARGO_PKG_VERSION") }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => match req.params["name"].as_str() {
            Some(name) => Ok(call_tool(ctx, name, &req.params["arguments"], cancel)),
            None => Err((-32602, "tools/call needs a tool name".to_owned())),
        },
        other => Err((-32601, format!("Method not found: {other}"))),
    };

    Some(match reply {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    })
}

fn call_tool(ctx: &Ctx, name: &str, args: &Value, cancel: &AtomicBool) -> Value {
    match execute_tool_with_cancel(ctx, name, args, cancel) {
        Ok(payload) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_default() }],
            "structuredContent": payload
        }),
        Err(err) => json!({
            "isError": true,
            "content": [{ "type": "text", "text": err }]
        }),
    }
}

fn validate_repo_file_arg(root: &Path, path: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("missing required argument: path".to_owned());
    }
    let joined = launch::inside(root, Some(path)).map_err(|e| e.to_string())?;
    let has_git_comp = Path::new(path).components().any(|c| match c {
        Component::Normal(seg) => {
            let s = seg.to_string_lossy();
            if cfg!(windows) {
                s.eq_ignore_ascii_case(".git")
            } else {
                s == ".git"
            }
        }
        _ => false,
    });
    if has_git_comp {
        return Err(format!("{path} isn't inside the work tree"));
    }
    if let Ok(canon_root) = std::fs::canonicalize(root)
        && let Some(parent) = joined.parent()
    {
        let mut probe = parent;
        while !probe.exists() {
            let Some(p) = probe.parent() else { break };
            probe = p;
        }
        if probe.exists()
            && let Ok(canon_probe) = std::fs::canonicalize(probe)
            && !canon_probe.starts_with(&canon_root)
        {
            return Err(format!("{path} resolves outside the repository"));
        }
    }
    Ok(())
}

/// Runs tool `name` with `args` (its MCP arguments); the CLI's commands come here too.
pub(crate) fn execute_tool(ctx: &Ctx, name: &str, args: &Value) -> Result<Value, String> {
    execute_tool_with_cancel(ctx, name, args, &AtomicBool::new(false))
}

fn execute_tool_with_cancel(
    ctx: &Ctx,
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let (opened, git_cli) = (&ctx.repo, &ctx.git);
    match name {
        "status" => {
            let st = agent_status(opened, git_cli).map_err(|e| e.to_string())?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }
        "diff" => {
            let path = args["path"]
                .as_str()
                .ok_or_else(|| "missing required argument: path".to_owned())?;
            validate_repo_file_arg(opened.root(), path)?;
            let side = if args["staged"].as_bool() == Some(true) {
                Side::Staged
            } else {
                Side::Unstaged
            };
            let d = opened
                .worktree_file_diff(path, side)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(d).map_err(|e| e.to_string())
        }
        "log" => {
            let count = usize::try_from(args["limit"].as_u64().unwrap_or(20))
                .unwrap_or(20)
                .clamp(0, 500);
            let mut graph = ctx
                .graph
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let current = match graph.as_ref() {
                Some(g) => g
                    .is_current(opened, false, GraphOrder::Ancestor)
                    .map_err(|e| e.to_string())?,
                None => false,
            };
            if !current {
                *graph = Some(
                    Graph::build(opened, false, GraphOrder::Ancestor).map_err(|e| e.to_string())?,
                );
            }
            let g = graph.as_ref().ok_or("no graph")?;
            let rows = g
                .rows(opened, 0, count.min(g.len()))
                .map_err(|e| e.to_string())?;
            serde_json::to_value(rows).map_err(|e| e.to_string())
        }
        "show" => {
            let commit = args["commit"]
                .as_str()
                .ok_or_else(|| "missing required argument: commit".to_owned())?;
            if let Some(path) = args["path"].as_str() {
                let d = opened
                    .commit_file_diff(commit, path)
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(d).map_err(|e| e.to_string())
            } else {
                let detail = opened.commit_detail(commit).map_err(|e| e.to_string())?;
                serde_json::to_value(detail).map_err(|e| e.to_string())
            }
        }
        "propose" => {
            let input: CreateProposalInput =
                serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
            let created = create_proposal(opened, git_cli, &input).map_err(|e| e.to_string())?;
            serde_json::to_value(created).map_err(|e| e.to_string())
        }
        "proposal" => {
            if let Some(id) = args["id"].as_str() {
                let p = get_proposal(opened, id).map_err(|e| e.to_string())?;
                serde_json::to_value(p).map_err(|e| e.to_string())
            } else {
                let list = list_proposals(opened).map_err(|e| e.to_string())?;
                serde_json::to_value(list).map_err(|e| e.to_string())
            }
        }
        "proposal_wait" => {
            let id = args["id"]
                .as_str()
                .ok_or_else(|| "missing required argument: id".to_owned())?;
            let timeout_secs = args["timeoutSecs"].as_u64().unwrap_or(300).clamp(1, 3600);
            let waited = wait_for_proposal_cancel(
                opened,
                id,
                timeout_secs,
                Duration::from_millis(250),
                cancel,
            )
            .map_err(|e| e.to_string())?;
            serde_json::to_value(waited).map_err(|e| e.to_string())
        }
        "withdraw" => {
            let id = args["id"]
                .as_str()
                .ok_or_else(|| "missing required argument: id".to_owned())?;
            let w = withdraw_proposal(opened, git_cli, id).map_err(|e| e.to_string())?;
            serde_json::to_value(w).map_err(|e| e.to_string())
        }
        "locks_list" => {
            let list = lfs::lfs_locks_list(git_cli, opened).map_err(|e| e.to_string())?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "locks_lock" => {
            let path = args["path"]
                .as_str()
                .ok_or_else(|| "missing required argument: path".to_owned())?;
            lfs::lfs_lock(git_cli, opened, path).map_err(|e| e.to_string())?;
            Ok(json!({ "locked": path }))
        }
        "locks_unlock" => {
            let path = args["path"]
                .as_str()
                .ok_or_else(|| "missing required argument: path".to_owned())?;
            let force = args["force"].as_bool() == Some(true);
            lfs::lfs_unlock(git_cli, opened, path, force).map_err(|e| e.to_string())?;
            Ok(json!({ "unlocked": path }))
        }
        unknown => Err(format!("Unknown or disallowed tool: {unknown}")),
    }
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "status",
            "description": "Inspect working tree & staged changes with stable hunk IDs and Unity/LFS risk flags (no git add -N).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "diff",
            "description": "Read diff for a working-copy or staged file.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string" },
                    "staged": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "log",
            "description": "List recent commit rows from git history.",
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer" } }
            }
        }),
        json!({
            "name": "show",
            "description": "Show commit metadata or file diff in a commit.",
            "inputSchema": {
                "type": "object",
                "required": ["commit"],
                "properties": {
                    "commit": { "type": "string" },
                    "path": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "propose",
            "description": "Stage hunks or paths into an isolated hidden ref refs/gitgud/proposals/<id> for human review in gitgud.",
            "inputSchema": {
                "type": "object",
                "required": ["message"],
                "properties": {
                    "message": { "type": "string" },
                    "why": { "type": "string" },
                    "agent": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" } },
                    "hunkIds": { "type": "array", "items": { "type": "string" } }
                }
            }
        }),
        json!({
            "name": "proposal",
            "description": "Check proposal approval status and human feedback comments.",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } }
            }
        }),
        json!({
            "name": "proposal_wait",
            "description": "Block up to timeoutSecs waiting for human verdict (approved, changesRequested, rejected, withdrawn) on a pending proposal.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "timeoutSecs": { "type": "integer", "minimum": 1, "maximum": 3600 }
                }
            }
        }),
        json!({
            "name": "withdraw",
            "description": "Withdraw an active proposal and clean up its hidden ref.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        }),
        json!({
            "name": "locks_list",
            "description": "List Git LFS file locks on the remote.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "locks_lock",
            "description": "Lock a binary/LFS asset path via git lfs lock.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": { "path": { "type": "string" } }
            }
        }),
        json!({
            "name": "locks_unlock",
            "description": "Unlock a Git LFS asset path.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string" },
                    "force": { "type": "boolean" }
                }
            }
        }),
    ]
}
