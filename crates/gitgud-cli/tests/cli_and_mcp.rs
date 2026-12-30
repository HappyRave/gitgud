use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use gitgud_git::testing::TestRepo;
use serde_json::{Value, json};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_gitgud-cli"))
}

/// Runs `gitgud-cli --repo <repo> <args>`.
fn cli(repo: &TestRepo, args: &[&str]) -> Output {
    bin()
        .arg("--repo")
        .arg(repo.path())
        .args(args)
        .output()
        .unwrap()
}

fn succeeded(out: &Output) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
}

/// What `gitgud-cli --json <args>` prints.
fn answer(repo: &TestRepo, args: &[&str]) -> Value {
    let out = cli(repo, &[&["--json"], args].concat());
    succeeded(&out);
    serde_json::from_slice(&out.stdout).unwrap()
}

/// A repo with an uncommitted edit of `a.txt`.
fn edited() -> TestRepo {
    let repo = TestRepo::init();
    repo.write("a.txt", "before\n").commit_all("initial");
    repo.write("a.txt", "after\n");
    repo
}

/// A running `gitgud-cli mcp`.
struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Mcp {
    fn start(repo: &TestRepo) -> Self {
        let mut child = bin()
            .arg("--repo")
            .arg(repo.path())
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, line: &[u8]) {
        self.stdin.write_all(line).unwrap();
        self.stdin.write_all(b"\n").unwrap();
        self.stdin.flush().unwrap();
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn request(&mut self, id: i64, method: &str, params: &Value) {
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(request.to_string().as_bytes());
    }

    fn start_tool(&mut self, id: i64, name: &str, arguments: &Value) {
        let params = json!({ "name": name, "arguments": arguments });
        self.request(id, "tools/call", &params);
    }

    /// The `result` of calling a tool.
    fn tool(&mut self, name: &str, arguments: &Value) -> Value {
        self.start_tool(1, name, arguments);
        self.read()["result"].take()
    }

    /// Closes its input, as an agent that goes away does.
    fn close(mut self) -> ExitStatus {
        drop(self.stdin);
        self.child.wait().unwrap()
    }
}

#[test]
fn cli_status_propose_withdraw_and_agent_setup() {
    let repo = edited();

    let status = answer(&repo, &["status"]);
    assert_eq!(status["files"][0]["path"], "a.txt");
    let hunk = status["files"][0]["hunks"][0]["id"].as_str().unwrap();

    let what = ["propose", "-m", "feat: cli proposal", "--why", "a test"];
    let which = ["--agent", "cli", "--hunk", hunk];
    let proposal = answer(&repo, &[&what[..], &which].concat());
    assert_eq!(proposal["status"], "pending");

    let withdrawn = answer(&repo, &["withdraw", proposal["id"].as_str().unwrap()]);
    assert_eq!(withdrawn["status"], "withdrawn");

    answer(&repo, &["agent", "setup", "--target", "generic", "--write"]);
    assert!(repo.path().join("GITGUD_AGENT.md").is_file());
}

#[test]
fn claude_setup_keeps_the_settings_there_and_adds_its_hook_once() {
    let repo = TestRepo::init();
    let settings = ".claude/settings.local.json";
    let mine = json!({ "permissions": { "allow": ["Bash(ls:*)"] } });
    repo.write(settings, &mine.to_string());

    for _ in 0..2 {
        let setup = ["agent", "setup", "--target", "claude"];
        answer(&repo, &[&setup[..], &["--write", "--with-hooks"]].concat());
    }

    let written = std::fs::read(repo.path().join(settings)).unwrap();
    let written: Value = serde_json::from_slice(&written).unwrap();
    assert_eq!(written["permissions"]["allow"][0], "Bash(ls:*)");
    assert_eq!(written["hooks"]["Stop"].as_array().unwrap().len(), 1);
}

#[test]
fn the_stop_hook_proposes_the_same_changes_once() {
    let repo = TestRepo::init();
    repo.write("a.txt", "v1\n").commit_all("initial");
    let stop = || answer(&repo, &["agent", "hook", "--event", "stop"]);
    assert_eq!(stop()["created"], false, "nothing changed");

    repo.write("a.txt", "v2\n");
    let first = stop();
    assert_eq!(first["created"], true);
    assert_eq!(stop()["created"], false, "the same changes again");

    // A wait on a proposal already decided on returns at once.
    let id = first["proposal"]["id"].as_str().unwrap();
    answer(&repo, &["withdraw", id]);
    let waited = answer(&repo, &["proposal", id, "--wait", "--timeout", "2"]);
    assert_eq!(waited["timedOut"], false);
    assert_eq!(waited["proposal"]["status"], "withdrawn");
}

#[test]
fn global_flags_dont_steal_the_values_of_others() {
    let repo = edited();
    let propose = ["propose", "-m", "--json", "--why", "--repo"];
    let out = cli(&repo, &[&propose[..], &["--path", "a.txt"]].concat());
    succeeded(&out);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("Created proposal "),
        "expected plain text output: {stdout}"
    );

    let unknown = cli(&repo, &["log", "--bogus"]);
    assert!(!unknown.status.success());
}

#[test]
fn agent_setup_in_a_subfolder_writes_at_the_root() {
    let repo = edited();
    let sub = repo.path().join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let out = bin()
        .args(["agent", "setup", "--target", "generic", "--write"])
        .current_dir(&sub)
        .output()
        .unwrap();
    succeeded(&out);
    assert!(repo.path().join("GITGUD_AGENT.md").is_file());
    assert!(!sub.join("GITGUD_AGENT.md").exists());
}

#[test]
fn mcp_exposes_reading_proposing_and_locking_only() {
    let repo = edited();
    let mut mcp = Mcp::start(&repo);
    mcp.request(1, "initialize", &json!({}));
    assert_eq!(mcp.read()["result"]["serverInfo"]["name"], "gitgud-mcp");

    mcp.request(2, "tools/list", &json!({}));
    let list = mcp.read();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    // Nothing here may move a branch or reach a remote's refs.
    assert_eq!(
        names,
        [
            "status",
            "diff",
            "log",
            "show",
            "propose",
            "proposal",
            "proposal_wait",
            "withdraw",
            "locks_list",
            "locks_lock",
            "locks_unlock",
        ]
    );
    mcp.close();
}

#[test]
fn mcp_proposes_withdraws_and_waits() {
    let repo = edited();
    let mut mcp = Mcp::start(&repo);
    let what = json!({ "message": "feat: mcp proposal", "paths": ["a.txt"] });
    let proposed = mcp.tool("propose", &what)["structuredContent"].take();
    assert_eq!(proposed["status"], "pending");

    let id = &proposed["id"];
    let withdrawn = mcp.tool("withdraw", &json!({ "id": id }));
    assert_eq!(withdrawn["structuredContent"]["status"], "withdrawn");

    let wait = json!({ "id": id, "timeoutSecs": 1 });
    let waited = mcp.tool("proposal_wait", &wait)["structuredContent"].take();
    assert_eq!(waited["timedOut"], false);
    assert_eq!(waited["proposal"]["status"], "withdrawn");
    mcp.close();
}

#[test]
fn mcp_answers_ping_while_a_proposal_wait_blocks() {
    let repo = edited();
    let mut mcp = Mcp::start(&repo);
    let what = json!({ "message": "m", "paths": ["a.txt"] });
    let id = mcp.tool("propose", &what)["structuredContent"]["id"].take();

    mcp.start_tool(2, "proposal_wait", &json!({ "id": id, "timeoutSecs": 3 }));
    mcp.request(3, "ping", &json!({}));
    mcp.request(4, "tools/call", &json!({}));
    mcp.start_tool(5, "log", &json!({}));

    let first = mcp.read();
    assert_eq!(first["id"], 3, "ping first: {first}");
    let rest: Vec<Value> = (0..3).map(|_| mcp.read()).collect();
    let by_id = |id: i64| rest.iter().find(|v| v["id"] == id).unwrap();
    assert_eq!(by_id(4)["error"]["code"], -32602, "no tool name");
    let log = &by_id(5)["result"];
    let text = log["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with('['), "log answered: {text}");
    assert!(
        log.get("structuredContent").is_none(),
        "the protocol only takes an object there"
    );
    assert_eq!(rest[2]["id"], 2, "the wait answers last");
    assert_eq!(by_id(2)["result"]["structuredContent"]["timedOut"], true);
    mcp.close();
}

#[test]
fn mcp_never_answers_a_cancelled_call() {
    let repo = edited();
    let mut mcp = Mcp::start(&repo);
    let what = json!({ "message": "m", "paths": ["a.txt"] });
    let id = mcp.tool("propose", &what)["structuredContent"]["id"].take();
    mcp.start_tool(2, "proposal_wait", &json!({ "id": id, "timeoutSecs": 60 }));
    mcp.start_tool(3, "proposal_wait", &json!({ "id": id, "timeoutSecs": 2 }));
    let cancelled = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } });
    mcp.send(cancelled.to_string().as_bytes());
    assert_eq!(mcp.read()["id"], 3, "the other one still answers");
    mcp.request(4, "ping", &json!({}));
    assert_eq!(mcp.read()["id"], 4);
    drop(mcp.stdin);
    let mut rest = String::new();
    mcp.stdout.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "");
    assert!(mcp.child.wait().unwrap().success());
}

#[test]
fn mcp_survives_requests_that_break_the_protocol() {
    let repo = edited();
    let mut mcp = Mcp::start(&repo);
    mcp.send(br#"{"id":1,"method":"ping"}"#);
    assert_eq!(mcp.read()["error"]["code"], -32600, "no jsonrpc");

    mcp.send(b"\xff\xfe");
    assert_eq!(mcp.read()["error"]["code"], -32700, "not UTF-8");

    // A null id is still a request, which gets its answer.
    mcp.send(br#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#);
    let ping = mcp.read();
    assert!(ping["result"].is_object() && ping["id"].is_null(), "{ping}");
    mcp.close();
}

#[test]
fn mcp_reads_nothing_outside_the_work_tree() {
    let repo = edited();
    // Both files are there to be read.
    let folder = repo.path().file_name().unwrap().to_str().unwrap();
    let outside = format!("../{folder}-secret.txt");
    repo.write(&outside, "secret\n");
    let mut mcp = Mcp::start(&repo);
    let answers = [&outside, ".git/config"].map(|path| mcp.tool("diff", &json!({ "path": path })));
    repo.remove(&outside);

    let why = ["isn't inside the repository", "isn't inside the work tree"];
    for (answer, why) in answers.iter().zip(why) {
        assert_eq!(answer["isError"], true, "{answer}");
        let text = answer["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(why), "{text}");
    }

    let shown = mcp.tool("show", &json!({ "commit": "HEAD" }));
    assert_eq!(shown["structuredContent"]["subject"], "initial");
    mcp.close();
}

#[test]
fn mcp_finishes_a_proposal_under_way_when_its_agent_goes() {
    let repo = edited();
    repo.git(&["config", "filter.slow.clean", "sleep 3; cat"]);
    repo.write(".gitattributes", "a.txt filter=slow\n");
    let mut mcp = Mcp::start(&repo);
    mcp.start_tool(1, "propose", &json!({ "message": "m", "paths": ["a.txt"] }));
    std::thread::sleep(Duration::from_millis(500));
    assert!(mcp.close().success());

    let refs = repo.git(&["for-each-ref", "refs/gitgud/proposals"]);
    assert_eq!(refs.lines().count(), 1, "{refs}");
}

#[test]
fn mcp_exits_with_its_agent_even_during_a_wait() {
    let repo = edited();
    let mut mcp = Mcp::start(&repo);
    let what = json!({ "message": "m", "paths": ["a.txt"] });
    let id = mcp.tool("propose", &what)["structuredContent"]["id"].take();
    mcp.start_tool(
        2,
        "proposal_wait",
        &json!({ "id": id, "timeoutSecs": 3600 }),
    );
    std::thread::sleep(Duration::from_millis(80));

    let closed = Instant::now();
    let status = mcp.close();
    assert!(status.success(), "{status:?}");
    assert!(closed.elapsed() < Duration::from_secs(3));
}
