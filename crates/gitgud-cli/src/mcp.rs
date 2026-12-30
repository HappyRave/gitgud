use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use gitgud_git::cli::GitCli;
use gitgud_git::lfs;
use gitgud_git::paths;
use gitgud_git::proposals::{
    CreateProposalInput, agent_status, create_proposal, get_proposal, list_proposals,
    wait_for_proposal, withdraw_proposal,
};
use gitgud_git::repo::{self, Error, Repo};
use gitgud_git::sync::lock;
use gitgud_git::worktree::Side;
use serde::Serialize;
use serde_json::{Value, json};

const MAX_CONCURRENT_TOOLS: usize = 16;
/// How long a read may go on once the input closed; a tool that writes always finishes.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const WRITING_TOOLS: [&str; 4] = ["propose", "withdraw", "locks_lock", "locks_unlock"];
/// The MCP versions spoken, the newest last: the one offered to a client that asks for another.
const PROTOCOLS: [&str; 3] = ["2024-11-05", "2025-03-26", STRUCTURED_SINCE];
/// The first version with `structuredContent`.
const STRUCTURED_SINCE: &str = "2025-06-18";

/// When a config file was written and its size; `None` for one that isn't there.
type Stamp = Option<(SystemTime, u64)>;
type Configs = Vec<(PathBuf, Stamp)>;

fn stamp(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Every config file `repo` was opened with, the machine's and the user's included, and
/// those of its own that may appear.
fn config_stamps(repo: &Repo) -> Configs {
    let gix = repo.gix();
    let mut files = vec![
        gix.common_dir().join("config"),
        gix.git_dir().join("config.worktree"),
    ];
    for section in gix.config_snapshot().plumbing().sections() {
        if let Some(path) = &section.meta().path
            && !files.contains(path)
        {
            files.push(path.clone());
        }
    }
    files.into_iter().map(|f| (f.clone(), stamp(&f))).collect()
}

#[derive(Debug)]
struct JsonRpcReq {
    id: Option<Value>,
    method: String,
    params: Value,
}

/// The repository a server answers for, kept open and refreshed when a git config changes.
pub(crate) struct Ctx {
    root: PathBuf,
    repo: Mutex<(Arc<Repo>, Configs)>,
    git: GitCli,
    structured_content: AtomicBool,
}

impl Ctx {
    pub(crate) fn open(repo_root: &Path) -> Result<Self, String> {
        let (opened, git) = crate::open_repo_and_git(repo_root)?;
        let configs = config_stamps(&opened);
        let root = opened.root().to_owned();
        Ok(Self {
            root,
            repo: Mutex::new((Arc::new(opened), configs)),
            git,
            structured_content: AtomicBool::new(true),
        })
    }

    fn repo(&self) -> Result<Arc<Repo>, String> {
        let mut guard = lock(&self.repo);
        if guard.1.iter().any(|(file, was)| stamp(file) != *was) {
            let fresh = repo::open(&self.root).map_err(|e| e.to_string())?;
            let configs = config_stamps(&fresh);
            *guard = (Arc::new(fresh), configs);
        } else {
            guard.0.invalidate_index_cache();
        }
        Ok(guard.0.clone())
    }
}

/// How many tools run, and how many of them write.
#[derive(Default)]
struct Running {
    all: usize,
    writing: usize,
}

struct WorkerGuard {
    active: Arc<(Mutex<Running>, Condvar)>,
    in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    key: Option<String>,
    writes: bool,
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            lock(&self.in_flight).remove(&key);
        }
        let mut running = lock(&self.active.0);
        running.all -= 1;
        running.writing -= usize::from(self.writes);
        self.active.1.notify_all();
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
        let mut out = lock(out);
        writeln!(out, "{msg}").map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())
    };
    let in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let active_workers = Arc::new((Mutex::new(Running::default()), Condvar::new()));
    let shutdown = Arc::new(AtomicBool::new(false));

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
                if let Some(flag) = lock(&in_flight).get(&key) {
                    flag.store(true, Ordering::Release);
                }
            }
            continue;
        }
        if req.method == "tools/call" {
            let Some(ref req_id) = req.id else {
                continue;
            };
            let writes = req.params["name"]
                .as_str()
                .is_some_and(|name| WRITING_TOOLS.contains(&name));
            {
                let mut running = lock(&active_workers.0);
                if running.all >= MAX_CONCURRENT_TOOLS {
                    drop(running);
                    send(
                        &out,
                        &rpc_error(req_id.clone(), -32000, "Too many concurrent tool calls"),
                    )?;
                    continue;
                }
                running.all += 1;
                running.writing += usize::from(writes);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let key = Some({
                let k = id_key(req_id);
                lock(&in_flight).insert(k.clone(), cancel.clone());
                k
            });
            let guard = WorkerGuard {
                active: active_workers.clone(),
                in_flight: in_flight.clone(),
                key,
                writes,
            };
            let (ctx, out, shutdown) = (ctx.clone(), out.clone(), shutdown.clone());
            std::thread::spawn(move || {
                let _guard = guard;
                if let Some(resp) = handle_request(&ctx, req, &cancel)
                    && !cancel.load(Ordering::Acquire)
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
    for flag in lock(&in_flight).values() {
        flag.store(true, Ordering::Release);
    }
    let (running, changed) = &*active_workers;
    drop(changed.wait_timeout_while(lock(running), SHUTDOWN_GRACE, |r| r.all > 0));
    drop(changed.wait_while(lock(running), |r| r.writing > 0));
    Ok(())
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
        "initialize" => {
            let asked = req.params["protocolVersion"].as_str();
            let negotiated = PROTOCOLS
                .into_iter()
                .find(|known| asked == Some(known))
                .unwrap_or(STRUCTURED_SINCE);
            ctx.structured_content
                .store(negotiated == STRUCTURED_SINCE, Ordering::Release);
            Ok(json!({
                "protocolVersion": negotiated,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "gitgud-mcp", "version": gitgud_git::APP_VERSION }
            }))
        }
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
        Ok(payload) => {
            let mut result = json!({
                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_default() }],
            });
            // The protocol wants an object there: a list is only in the text.
            if payload.is_object() && ctx.structured_content.load(Ordering::Acquire) {
                result["structuredContent"] = payload;
            }
            result
        }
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
    paths::inside(root, Some(path))
        .and_then(|_| paths::work_tree_path(root, path))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn required<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name]
        .as_str()
        .ok_or_else(|| format!("missing required argument: {name}"))
}

fn answer<T: Serialize>(result: Result<T, Error>) -> Result<Value, String> {
    let value = result.map_err(|e| e.to_string())?;
    serde_json::to_value(value).map_err(|e| e.to_string())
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
    let opened = ctx.repo()?;
    let git_cli = &ctx.git;
    match name {
        "status" => answer(agent_status(&opened, git_cli)),
        "diff" => {
            let path = required(args, "path")?;
            validate_repo_file_arg(opened.root(), path)?;
            let side = if args["staged"].as_bool() == Some(true) {
                Side::Staged
            } else {
                Side::Unstaged
            };
            answer(opened.worktree_file_diff(path, side))
        }
        "log" => {
            let count = usize::try_from(args["limit"].as_u64().unwrap_or(20))
                .unwrap_or(20)
                .clamp(0, 500);
            answer(opened.recent_commits(count))
        }
        "show" => {
            let commit = required(args, "commit")?;
            match args["path"].as_str() {
                Some(path) => answer(opened.commit_file_diff(commit, path)),
                None => answer(opened.commit_detail(commit)),
            }
        }
        "propose" => {
            let input: CreateProposalInput =
                serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
            answer(create_proposal(&opened, git_cli, &input))
        }
        "proposal" => match args["id"].as_str() {
            Some(id) => answer(get_proposal(&opened, id)),
            None => answer(list_proposals(&opened)),
        },
        "proposal_wait" => {
            let id = required(args, "id")?;
            let timeout_secs = args["timeoutSecs"].as_u64().unwrap_or(300).clamp(1, 3600);
            let poll = Duration::from_millis(250);
            answer(wait_for_proposal(&opened, id, timeout_secs, poll, cancel))
        }
        "withdraw" => answer(withdraw_proposal(&opened, git_cli, required(args, "id")?)),
        "locks_list" => answer(lfs::lfs_locks_list(git_cli, &opened)),
        "locks_lock" => {
            let path = required(args, "path")?;
            validate_repo_file_arg(opened.root(), path)?;
            lfs::lfs_lock(git_cli, &opened, path).map_err(|e| e.to_string())?;
            Ok(json!({ "locked": path }))
        }
        "locks_unlock" => {
            let path = required(args, "path")?;
            validate_repo_file_arg(opened.root(), path)?;
            let force = args["force"].as_bool() == Some(true);
            lfs::lfs_unlock(git_cli, &opened, path, force).map_err(|e| e.to_string())?;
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
            "description": "Block up to timeoutSecs waiting for human verdict (approved, changesRequested, rejected, withdrawn) on a pending proposal. Approved with `staged: true`: its files are staged, and the user has yet to commit them.",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_tools_refuse_paths_outside_work_tree() {
        let repo = gitgud_git::testing::TestRepo::init();
        let ctx = Ctx::open(repo.path()).unwrap();
        let cancel = AtomicBool::new(false);
        for tool in ["locks_lock", "locks_unlock"] {
            for bad in ["../outside.bin", ".git/config"] {
                let err = execute_tool_with_cancel(&ctx, tool, &json!({ "path": bad }), &cancel)
                    .unwrap_err();
                assert!(
                    err.contains("isn't inside") || err.contains("work tree"),
                    "{tool} {bad}: {err}"
                );
            }
        }
    }

    #[test]
    fn the_protocol_version_agreed_on_decides_about_structured_content() {
        let repo = gitgud_git::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let ctx = Ctx::open(repo.path()).unwrap();
        let cancel = AtomicBool::new(false);
        for (asked, agreed, structured) in [
            ("2024-11-05", "2024-11-05", false),
            ("2025-03-26", "2025-03-26", false),
            ("2025-06-18", "2025-06-18", true),
            ("2099-01-01", "2025-06-18", true),
        ] {
            let req = JsonRpcReq {
                id: Some(json!(1)),
                method: "initialize".into(),
                params: json!({ "protocolVersion": asked }),
            };
            let reply = handle_request(&ctx, req, &cancel).unwrap();
            assert_eq!(reply["result"]["protocolVersion"], agreed, "{asked}");
            let status = call_tool(&ctx, "status", &json!({}), &cancel);
            assert_eq!(
                status["structuredContent"].is_object(),
                structured,
                "{asked}"
            );
            let log = call_tool(&ctx, "log", &json!({ "limit": 1 }), &cancel);
            assert!(log.get("structuredContent").is_none(), "{asked}: a list");
        }
    }

    #[test]
    fn a_changed_git_config_reopens_the_repo() {
        let repo = gitgud_git::testing::TestRepo::init();
        let extra = repo.path().join("extra.config");
        std::fs::write(&extra, "").unwrap();
        repo.git(&["config", "include.path", extra.to_str().unwrap()]);
        std::fs::write(&extra, "[core]\n\tabbrev = 9\n").unwrap();
        let ctx = Ctx::open(repo.path()).unwrap();
        let mut before = ctx.repo().unwrap();
        assert!(
            Arc::ptr_eq(&before, &ctx.repo().unwrap()),
            "nothing changed"
        );
        for file in [
            repo.path().join(".git/config"),
            repo.path().join(".git/config.worktree"),
            extra,
        ] {
            let mut content = std::fs::read(&file).unwrap_or_default();
            content.push(b'\n');
            std::fs::write(&file, content).unwrap();
            let after = ctx.repo().unwrap();
            assert!(!Arc::ptr_eq(&before, &after), "{}", file.display());
            before = after;
        }
    }
}
