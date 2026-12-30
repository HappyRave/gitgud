mod mcp;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use gitgud_git::agent_setup::{
    AgentTarget, agent_setup_text, claude_stop_hook_snippet, run_agent_hook, write_agent_setup,
};
use gitgud_git::cli::GitCli;
use gitgud_git::git;
use gitgud_git::repo;
use serde_json::{Value, json};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("gitgud-cli error: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Clone, Debug)]
struct Arg {
    value: String,
    literal: bool,
}

fn run() -> Result<(), String> {
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    let mut repo_path = PathBuf::from(".");
    let mut json_out = false;

    let mut pos: Vec<Arg> = Vec::new();
    let mut i = 0;
    let mut after_dash_dash = false;
    while i < raw.len() {
        if after_dash_dash {
            pos.push(Arg {
                value: std::mem::take(&mut raw[i]),
                literal: true,
            });
            i += 1;
            continue;
        }
        match raw[i].as_str() {
            "--" => {
                after_dash_dash = true;
            }
            "--version" | "-V" if pos.is_empty() => {
                println!("gitgud-cli {}", gitgud_git::APP_VERSION);
                return Ok(());
            }
            "--repo" | "-C" => {
                i += 1;
                let val = raw.get(i).ok_or("--repo requires a path")?;
                repo_path = PathBuf::from(val);
            }
            "--json" => {
                json_out = true;
            }
            "-m" | "--message" | "--why" | "--agent" | "--path" | "--hunk" | "-n" | "--limit"
            | "--timeout" | "--target" | "--event" => {
                pos.push(Arg {
                    value: std::mem::take(&mut raw[i]),
                    literal: false,
                });
                if i + 1 < raw.len() {
                    i += 1;
                    pos.push(Arg {
                        value: std::mem::take(&mut raw[i]),
                        literal: true,
                    });
                }
            }
            _ => pos.push(Arg {
                value: std::mem::take(&mut raw[i]),
                literal: false,
            }),
        }
        i += 1;
    }

    if pos.is_empty()
        || (!pos[0].literal && matches!(pos[0].value.as_str(), "--help" | "-h" | "help"))
    {
        print_usage();
        return Ok(());
    }

    let sub = pos[0].value.as_str();
    let rest = &pos[1..];
    if sub == "mcp" {
        if let Some(extra) = rest.first() {
            return Err(format!("unexpected mcp argument: {}", extra.value));
        }
        return mcp::serve_stdio(&repo_path);
    }

    if sub == "agent" {
        let strs: Vec<String> = rest.iter().map(|a| a.value.clone()).collect();
        return handle_agent(&repo_path, &strs, json_out);
    }

    // The same tools the MCP server offers, with the CLI's flags as their arguments.
    let (tool, args) = tool_call(sub, rest)?;
    let ctx = mcp::Ctx::open(&repo_path)?;
    let out = mcp::execute_tool(&ctx, tool, &args)?;
    match text_of(tool, &out).filter(|_| !json_out) {
        Some(text) => println!("{text}"),
        None => println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}

/// The MCP tool and arguments for CLI command `sub` with flags `rest`.
fn tool_call(sub: &str, rest: &[Arg]) -> Result<(&'static str, Value), String> {
    let value_after = |idx: usize, what: &str| -> Result<String, String> {
        rest.get(idx + 1)
            .map(|a| a.value.clone())
            .ok_or_else(|| what.to_owned())
    };
    fn flag(a: &Arg) -> Option<&str> {
        (!a.literal).then_some(a.value.as_str())
    }
    match sub {
        "status" => {
            if let Some(extra) = rest.first() {
                return Err(format!("unexpected status argument: {}", extra.value));
            }
            Ok(("status", json!({})))
        }
        "diff" => {
            let mut staged = false;
            let mut path: Option<String> = None;
            let mut idx = 0;
            while idx < rest.len() {
                match flag(&rest[idx]) {
                    Some("--staged") => staged = true,
                    Some("--path") => {
                        path = Some(value_after(idx, "--path requires a file")?);
                        idx += 1;
                    }
                    _ if path.is_none() => path = Some(rest[idx].value.clone()),
                    _ => return Err(format!("unexpected argument: {}", rest[idx].value)),
                }
                idx += 1;
            }
            let path = path.ok_or("diff requires <path>")?;
            Ok(("diff", json!({ "path": path, "staged": staged })))
        }
        "log" => {
            let mut limit = 20u64;
            let mut idx = 0;
            while idx < rest.len() {
                if matches!(flag(&rest[idx]), Some("-n" | "--limit")) {
                    limit = value_after(idx, "-n requires an integer")?
                        .parse()
                        .map_err(|_| "-n requires an integer")?;
                    idx += 1;
                } else {
                    return Err(format!("unknown log flag: {}", rest[idx].value));
                }
                idx += 1;
            }
            Ok(("log", json!({ "limit": limit })))
        }
        "show" => {
            let commit = rest
                .first()
                .map(|a| a.value.as_str())
                .ok_or("show requires <commit>")?;
            if let Some(extra) = rest.get(2) {
                return Err(format!("unexpected show argument: {}", extra.value));
            }
            Ok((
                "show",
                json!({ "commit": commit, "path": rest.get(1).map(|a| a.value.as_str()) }),
            ))
        }
        "propose" => {
            let (mut message, mut why, mut agent) = (String::new(), None, None);
            let (mut paths, mut hunks) = (Vec::new(), Vec::new());
            let mut idx = 0;
            while idx < rest.len() {
                match flag(&rest[idx]) {
                    Some("-m" | "--message") => {
                        message = value_after(idx, "-m requires a message")?;
                    }
                    Some("--why") => why = Some(value_after(idx, "--why requires text")?),
                    Some("--agent") => agent = Some(value_after(idx, "--agent requires a name")?),
                    Some("--path") => paths.push(value_after(idx, "--path requires a path")?),
                    Some("--hunk") => hunks.push(value_after(idx, "--hunk requires an id")?),
                    _ => return Err(format!("unknown propose flag: {}", rest[idx].value)),
                }
                idx += 2;
            }
            Ok((
                "propose",
                json!({ "message": message, "why": why, "agent": agent, "paths": paths, "hunkIds": hunks }),
            ))
        }
        "proposal" => {
            let mut id: Option<String> = None;
            let mut wait = false;
            let mut timeout_secs = 300u64;
            let mut idx = 0;
            while idx < rest.len() {
                match flag(&rest[idx]) {
                    Some("--wait") => wait = true,
                    Some("--timeout") => {
                        timeout_secs = value_after(idx, "--timeout requires seconds")?
                            .parse()
                            .map_err(|_| "--timeout requires an integer number of seconds")?;
                        idx += 1;
                    }
                    _ if id.is_none() => id = Some(rest[idx].value.clone()),
                    _ => return Err(format!("unexpected proposal argument: {}", rest[idx].value)),
                }
                idx += 1;
            }
            if wait {
                let id = id.ok_or("proposal --wait requires <id>")?;
                Ok((
                    "proposal_wait",
                    json!({ "id": id, "timeoutSecs": timeout_secs }),
                ))
            } else {
                Ok(("proposal", json!({ "id": id })))
            }
        }
        "withdraw" => {
            let id = rest
                .first()
                .map(|a| a.value.as_str())
                .ok_or("withdraw requires <id>")?;
            if let Some(extra) = rest.get(1) {
                return Err(format!("unexpected withdraw argument: {}", extra.value));
            }
            Ok(("withdraw", json!({ "id": id })))
        }
        "locks" => match rest.first().map(|a| a.value.as_str()).unwrap_or("list") {
            "list" => {
                if let Some(extra) = rest.get(1) {
                    return Err(format!("unexpected locks list argument: {}", extra.value));
                }
                Ok(("locks_list", json!({})))
            }
            "lock" => {
                let path = rest
                    .get(1)
                    .map(|a| a.value.as_str())
                    .ok_or("locks lock requires <path>")?;
                if let Some(extra) = rest.get(2) {
                    return Err(format!("unexpected locks lock argument: {}", extra.value));
                }
                Ok(("locks_lock", json!({ "path": path })))
            }
            "unlock" => {
                let mut path: Option<&str> = None;
                let mut force = false;
                for arg in &rest[1..] {
                    if flag(arg) == Some("--force") {
                        force = true;
                    } else if !arg.literal && arg.value.starts_with('-') {
                        return Err(format!("unknown locks unlock flag: {}", arg.value));
                    } else if path.is_none() {
                        path = Some(arg.value.as_str());
                    } else {
                        return Err(format!("unexpected locks unlock argument: {}", arg.value));
                    }
                }
                let path = path.ok_or("locks unlock requires <path>")?;
                Ok(("locks_unlock", json!({ "path": path, "force": force })))
            }
            other => Err(format!("unknown locks subcommand: {other}")),
        },
        other => Err(format!("unknown command: {other}")),
    }
}

/// The plain-text answer of `tool` for a person, where it has one (else JSON).
fn text_of(tool: &str, out: &Value) -> Option<String> {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    match tool {
        "status" => {
            let mut lines = vec![format!("Root: {}", s(&out["root"]))];
            for f in list(&out["files"]) {
                let hunks = list(&f["hunks"]);
                lines.push(format!("{} ({} hunks)", s(&f["path"]), hunks.len()));
                for h in hunks {
                    lines.push(format!(
                        "  {} {} {}",
                        s(&h["id"]),
                        s(&h["side"]),
                        s(&h["preview"])
                    ));
                }
            }
            for r in list(&out["riskFlags"]) {
                lines.push(format!(
                    "RISK [{}] {}: {}",
                    s(&r["kind"]),
                    s(&r["path"]),
                    s(&r["detail"])
                ));
            }
            Some(lines.join("\n"))
        }
        "log" => Some(
            list(out)
                .iter()
                .map(|r| {
                    format!(
                        "{} {} ({})",
                        s(&r["shortId"]),
                        s(&r["subject"]),
                        s(&r["author"])
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        "propose" => Some(format!(
            "Created proposal {} ({})",
            s(&out["id"]),
            s(&out["shortCommit"])
        )),
        "locks_lock" => Some(format!("Locked {}", s(&out["locked"]))),
        "locks_unlock" => Some(format!("Unlocked {}", s(&out["unlocked"]))),
        _ => None,
    }
}

pub(crate) fn open_repo_and_git(repo_root: &Path) -> Result<(repo::Repo, GitCli), String> {
    let opened = repo::open(repo_root).map_err(|e| e.to_string())?;
    let git_cli = GitCli::new(&git::locate().map_err(|e| e.to_string())?);
    Ok((opened, git_cli))
}

fn handle_agent(repo_root: &Path, args: &[String], json_out: bool) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("setup") => handle_agent_setup(repo_root, &args[1..], json_out),
        Some("hook") => handle_agent_hook(repo_root, &args[1..], json_out),
        _ => Err(
            "expected `agent setup [--target claude|codex|cursor|generic] [--write] [--with-hooks]` or `agent hook [--event stop]`"
                .into(),
        ),
    }
}

fn handle_agent_setup(repo_root: &Path, args: &[String], json_out: bool) -> Result<(), String> {
    let mut target = AgentTarget::Generic;
    let mut write_file = false;
    let mut with_hooks = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--target" => {
                i += 1;
                target = args.get(i).ok_or("--target requires a value")?.parse()?;
            }
            "--write" => write_file = true,
            "--with-hooks" => with_hooks = true,
            other => return Err(format!("unknown agent setup flag: {other}")),
        }
        i += 1;
    }
    if with_hooks && target != AgentTarget::Claude {
        return Err("--with-hooks currently supports --target claude only".into());
    }

    let opened = repo::open(repo_root).map_err(|e| e.to_string())?;
    let root = opened.root();
    let skill_text = agent_setup_text();
    let dest = root.join(target.rel_path());
    let hook_rel = if write_file {
        write_agent_setup(root, target, with_hooks).map_err(|e| e.to_string())?
    } else {
        None
    };

    if json_out {
        println!(
            "{}",
            serde_json::json!({
                "target": target,
                "path": dest.to_string_lossy(),
                "written": write_file,
                "content": skill_text,
                "withHooks": with_hooks,
                "hookPath": hook_rel.as_deref(),
                "hookSnippet": if with_hooks { Some(claude_stop_hook_snippet()) } else { None },
            })
        );
    } else if write_file {
        println!("Wrote {}", dest.display());
        if let Some(hr) = &hook_rel {
            println!("Updated {}", root.join(hr).display());
        }
    } else {
        println!("Target: {}\n\n{skill_text}", dest.display());
        if with_hooks {
            println!("\nHook snippet:\n{}", claude_stop_hook_snippet());
        }
    }
    Ok(())
}

fn handle_agent_hook(repo_root: &Path, args: &[String], json_out: bool) -> Result<(), String> {
    let mut event = "stop";
    let mut agent = "claude";
    let mut message: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--event" => {
                i += 1;
                event = args
                    .get(i)
                    .map(String::as_str)
                    .ok_or("--event requires a value")?;
            }
            "--agent" => {
                i += 1;
                agent = args
                    .get(i)
                    .map(String::as_str)
                    .ok_or("--agent requires a value")?;
            }
            "-m" | "--message" => {
                i += 1;
                message = Some(args.get(i).ok_or("-m requires a message")?.clone());
            }
            other => return Err(format!("unknown agent hook flag: {other}")),
        }
        i += 1;
    }
    if event != "stop" {
        return Err(format!("unsupported hook event: {event} (supported: stop)"));
    }

    let (opened, git_cli) = open_repo_and_git(repo_root)?;
    let created =
        run_agent_hook(&opened, &git_cli, agent, message.as_deref()).map_err(|e| e.to_string())?;

    if json_out {
        match &created {
            Some(p) => println!("{}", serde_json::json!({ "created": true, "proposal": p })),
            None => println!(
                "{}",
                serde_json::json!({ "created": false, "reason": "no_new_changes" })
            ),
        }
    } else if let Some(p) = &created {
        println!("Created proposal {} ({})", p.id, p.short_commit);
    } else {
        println!("No new changes to propose");
    }
    Ok(())
}

fn print_usage() {
    println!(
        "\
gitgud-cli [--repo <path>] [--json] [--version] <command>
  status | diff [--staged] [--path <file>] | log [-n <N>] | show <commit> [<path>]
  propose -m <msg> [--why <why>] [--agent <name>] [--path <p>...] [--hunk <id>...]
  proposal [<id>] [--wait] [--timeout <secs>] | withdraw <id>
  locks [list | lock <path> | unlock <path> [--force]]
  agent setup [--target claude|codex|cursor|generic] [--write] [--with-hooks]
  agent hook [--event stop] [--agent <name>] [-m <msg>]
  mcp [--repo <path>]"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_call_handles_literal_args_and_rejects_extras() {
        let args = [Arg {
            value: "--staged".into(),
            literal: true,
        }];
        let (tool, params) = tool_call("diff", &args).unwrap();
        assert_eq!(tool, "diff");
        assert_eq!(params["staged"], false);
        assert_eq!(params["path"], "--staged");

        assert!(
            tool_call(
                "status",
                &[Arg {
                    value: "extra".into(),
                    literal: false
                }]
            )
            .is_err()
        );
        assert!(
            tool_call(
                "withdraw",
                &[
                    Arg {
                        value: "id1".into(),
                        literal: false
                    },
                    Arg {
                        value: "extra".into(),
                        literal: false
                    }
                ]
            )
            .is_err()
        );
        assert!(
            tool_call(
                "locks",
                &[
                    Arg {
                        value: "list".into(),
                        literal: false
                    },
                    Arg {
                        value: "extra".into(),
                        literal: false
                    }
                ]
            )
            .is_err()
        );
    }
}
