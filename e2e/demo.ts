import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const AUTHORS = {
  ada: "Ada Lovelace <ada@skyhop.invalid>",
  grace: "Grace Hopper <grace@skyhop.invalid>",
  alan: "Alan Turing <alan@skyhop.invalid>",
  margaret: "Margaret Hamilton <margaret@skyhop.invalid>",
  linus: "Linus Torvalds <linus@skyhop.invalid>",
};
type Author = keyof typeof AUTHORS;

const SCRIPT_GUID = "5f1c2a9e8b7d4c3fa2e1d0c9b8a7f6e5";
const HOUR = 3600;

/** A small repository driven through the git CLI, with fake authors and dates relative to now. */
class Demo {
  readonly path: string;

  constructor(path: string) {
    this.path = path;
    mkdirSync(path, { recursive: true });
    this.git("init", "-q", "-b", "main");
    for (const [key, value] of [
      ["user.name", "Ada Lovelace"],
      ["user.email", "ada@skyhop.invalid"],
      ["core.autocrlf", "false"],
      ["commit.gpgsign", "false"],
    ]) {
      this.git("config", key, value);
    }
  }

  git(...args: string[]): string {
    return execFileSync("git", args, { cwd: this.path, encoding: "utf8", env: { ...process.env, GIT_TERMINAL_PROMPT: "0" } });
  }

  /** Writes the files; a new script under Assets/ gets its .meta, as Unity would. */
  write(files: Record<string, string>): this {
    for (const [rel, text] of Object.entries(files)) {
      const file = join(this.path, rel);
      mkdirSync(join(file, ".."), { recursive: true });
      writeFileSync(file, text);
      if (rel.startsWith("Assets/") && rel.endsWith(".cs") && !existsSync(`${file}.meta`)) {
        writeFileSync(`${file}.meta`, meta(createHash("md5").update(rel).digest("hex")));
      }
    }
    return this;
  }

  commit(who: Author, hoursAgo: number, message: string, files: Record<string, string> = {}): this {
    this.write(files);
    this.git("add", "-A");
    const [name, email] = AUTHORS[who].split(/ <|>/);
    const date = `${Math.floor(Date.now() / 1000 - hoursAgo * HOUR)} +0100`;
    execFileSync("git", ["commit", "-q", "--allow-empty", "-m", message], {
      cwd: this.path,
      env: {
        ...process.env,
        GIT_AUTHOR_NAME: name,
        GIT_AUTHOR_EMAIL: email,
        GIT_AUTHOR_DATE: date,
        GIT_COMMITTER_NAME: name,
        GIT_COMMITTER_EMAIL: email,
        GIT_COMMITTER_DATE: date,
      },
    });
    return this;
  }

  /** Gives the repo a bare `origin` beside it with every branch, `main` tracking it. */
  publish(): string {
    const bare = `${this.path}-origin.git`;
    this.git("clone", "-q", "--bare", ".", bare);
    this.git("remote", "add", "origin", bare);
    this.git("fetch", "-q", "origin");
    this.git("branch", "-q", "--set-upstream-to=origin/main", "main");
    return bare;
  }
}

function player(o: { speed: string; jump: string; maxJumps?: string; air?: string; check?: string }): string {
  return `using UnityEngine;

public class PlayerController : MonoBehaviour
{
    public float moveSpeed = ${o.speed}f;
    public float jumpForce = ${o.jump}f;
    public int maxJumps = ${o.maxJumps ?? "1"};
    public float airControl = ${o.air ?? "1"}f;

    Rigidbody2D m_Body;
    int m_JumpsLeft;
    bool m_Grounded;

    void Awake()
    {
        m_Body = GetComponent<Rigidbody2D>();
    }

    void Update()
    {
        var x = Input.GetAxisRaw("Horizontal");
        var control = m_Grounded ? 1f : airControl;
        m_Body.linearVelocity = new Vector2(x * moveSpeed * control, m_Body.linearVelocity.y);

        if (Input.GetButtonDown("Jump") && m_JumpsLeft > 0)
        {
            m_Body.linearVelocity = new Vector2(m_Body.linearVelocity.x, jumpForce);
            m_JumpsLeft--;
        }
${o.check ?? ""}    }

    void OnCollisionEnter2D(Collision2D hit)
    {
        m_Grounded = true;
        m_JumpsLeft = maxJumps;
    }
}
`;
}

const csharp = (name: string, body: string) =>
  `using UnityEngine;\n\npublic class ${name} : MonoBehaviour\n{\n${body}}\n`;

const meta = (guid: string) => `fileFormatVersion: 2\nguid: ${guid}\nMonoImporter:\n  serializedVersion: 2\n`;

/**
 * "skyhop": a little platformer with feature branches, tags, a merge, an origin one commit behind,
 * and a working copy with a staged, an unstaged and two untracked files.
 */
export function skyhop(path: string): string {
  const r = new Demo(path);
  r.commit("ada", 260, "Initial project: player movement and jump", {
    ".gitignore": "Library/\nTemp/\nLogs/\nobj/\n",
    "README.md": "# skyhop\n\nHop between floating islands.\n",
    "ProjectSettings/ProjectVersion.txt": "m_EditorVersion: 6000.0.32f1\n",
    "Assets/Scripts/PlayerController.cs": player({ speed: "6", jump: "8" }),
    "Assets/Scripts/PlayerController.cs.meta": meta(SCRIPT_GUID),
  });
  r.commit("grace", 240, "Floating islands bob up and down", {
    "Assets/Scripts/Island.cs": csharp("Island", "    public float bob = 0.4f;\n\n    void Update()\n    {\n        transform.position += Vector3.up * Mathf.Sin(Time.time) * bob * Time.deltaTime;\n    }\n"),
  });
  r.git("tag", "-a", "v0.1.0", "-m", "First playable");
  r.commit("linus", 220, "Add jump counter", { "Assets/Scripts/PlayerController.cs": player({ speed: "6", jump: "8", maxJumps: "1" }) });
  r.git("checkout", "-q", "-b", "feature/double-jump");
  r.commit("linus", 200, "Double jump: reset jumps on landing", { "Assets/Scripts/PlayerController.cs": player({ speed: "6", jump: "8", maxJumps: "2" }) });
  r.git("checkout", "-q", "main");
  r.commit("ada", 190, "Coins you can collect", { "Assets/Scripts/Coin.cs": csharp("Coin", "    public int value = 1;\n") });
  r.commit("ada", 170, "Score board with TextMeshPro label", {
    "Assets/Scripts/ScoreBoard.cs": csharp("ScoreBoard", "    public TMPro.TMP_Text label;\n    int m_Score;\n\n    public void Add(int points)\n    {\n        m_Score += points;\n        label.text = m_Score.ToString();\n    }\n"),
  });
  r.git("merge", "-q", "--no-ff", "--no-commit", "feature/double-jump");
  r.commit("ada", 165, "Merge branch 'feature/double-jump'");
  r.git("checkout", "-q", "-b", "feature/wind-zones");
  r.commit("margaret", 150, "Wind zones push the player sideways", { "Assets/Scripts/WindZone.cs": csharp("WindZone2D", "    public Vector2 force = new Vector2(4f, 0f);\n") });
  r.commit("margaret", 120, "Stronger wind with a little lift", { "Assets/Scripts/WindZone.cs": csharp("WindZone2D", "    public Vector2 force = new Vector2(6f, 1.5f);\n") });
  r.git("checkout", "-q", "main");
  r.commit("ada", 100, "Tune move speed after playtest", { "Assets/Scripts/PlayerController.cs": player({ speed: "7.5", jump: "8", maxJumps: "2" }) });
  r.commit("grace", 80, "Islands bob a bit higher", {
    "Assets/Scripts/Island.cs": csharp("Island", "    public float bob = 0.6f;\n\n    void Update()\n    {\n        transform.position += Vector3.up * Mathf.Sin(Time.time) * bob * Time.deltaTime;\n    }\n"),
  });
  r.git("tag", "-a", "v0.2.0", "-m", "Islands and wind");
  r.git("checkout", "-q", "-b", "fix/coin-sound");
  r.commit("alan", 60, "Play a sound when a coin is picked up", { "Assets/Scripts/Coin.cs": csharp("Coin", "    public int value = 1;\n    public AudioClip pickup;\n") });
  r.git("checkout", "-q", "main");
  r.commit("ada", 30, "README: controls", { "README.md": "# skyhop\n\nHop between floating islands.\n\n- Arrows: move\n- Space: jump (twice in the air)\n" });

  r.publish();
  for (const b of ["feature/wind-zones", "fix/coin-sound"]) {
    r.git("branch", "-q", `--set-upstream-to=origin/${b}`, b);
  }
  r.git("branch", "-q", "-D", "feature/double-jump");
  r.git("push", "-q", "origin", "--delete", "feature/double-jump");

  r.commit("ada", 10, "Higher jump to reach the far islands", { "Assets/Scripts/PlayerController.cs": player({ speed: "7.5", jump: "10.5", maxJumps: "2" }) });
  r.git("checkout", "-q", "-b", "feature/floaty-jump");
  r.commit("grace", 9, "Floaty jump: lower force, less gravity in the air", { "Assets/Scripts/PlayerController.cs": player({ speed: "7.5", jump: "9", maxJumps: "2", air: "0.8" }) });
  r.git("push", "-q", "-u", "origin", "feature/floaty-jump");
  r.git("checkout", "-q", "main");

  r.write({
    "Assets/Scripts/ScoreBoard.cs": csharp("ScoreBoard", "    public TMPro.TMP_Text label;\n    int m_Score;\n\n    public void Add(int points)\n    {\n        m_Score += points;\n        label.text = $\"{m_Score:000}\";\n    }\n"),
  });
  r.git("add", "Assets/Scripts/ScoreBoard.cs");
  r.write({
    "Assets/Scripts/PlayerController.cs": player({
      speed: "7.5",
      jump: "10.5",
      maxJumps: "2",
      air: "0.6",
      check: "\n        if (m_Body.position.y < -20f)\n        {\n            Checkpoint.Respawn(m_Body);\n        }\n",
    }),
    "Assets/Scripts/Checkpoint.cs": csharp("Checkpoint", "    static Vector2 s_Last;\n\n    public static void Respawn(Rigidbody2D body)\n    {\n        body.position = s_Last;\n    }\n"),
    "Assets/Scripts/Checkpoint.cs.meta": meta("0b9d8c7e6f5a4b3c2d1e0f9a8b7c6d5e"),
  });
  return path;
}

function prefab(p: { speed: string; jump: string; jumps: string; air: string; coyote: string; gravity: string; x: string }): string {
  return `%YAML 1.1
%TAG !u! tag:unity3d.com,2011:
--- !u!1 &1001
GameObject:
  m_ObjectHideFlags: 0
  serializedVersion: 6
  m_Component:
  - component: {fileID: 1002}
  - component: {fileID: 1003}
  - component: {fileID: 1004}
  m_Layer: 0
  m_Name: Player
  m_TagString: Player
  m_IsActive: 1
--- !u!4 &1002
Transform:
  m_ObjectHideFlags: 0
  m_GameObject: {fileID: 1001}
  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}
  m_LocalPosition: {x: ${p.x}, y: 1, z: 0}
  m_LocalScale: {x: 1, y: 1, z: 1}
  m_Children: []
  m_Father: {fileID: 0}
--- !u!50 &1003
Rigidbody2D:
  m_ObjectHideFlags: 0
  m_GameObject: {fileID: 1001}
  m_BodyType: 0
  m_Mass: 1
  m_LinearDrag: 0
  m_GravityScale: ${p.gravity}
  m_Interpolate: 1
--- !u!114 &1004
MonoBehaviour:
  m_ObjectHideFlags: 0
  m_GameObject: {fileID: 1001}
  m_Enabled: 1
  m_Script: {fileID: 11500000, guid: ${SCRIPT_GUID}, type: 3}
  m_Name:
  moveSpeed: ${p.speed}
  jumpForce: ${p.jump}
  maxJumps: ${p.jumps}
  airControl: ${p.air}
  coyoteTime: ${p.coyote}
`;
}

/** A Unity repo whose Player prefab was tuned on main and on feature/floaty-jump: merging clashes. */
export function skyhopPrefabs(path: string): string {
  const base = { speed: "6", jump: "10", jumps: "2", air: "0.5", coyote: "0.1", gravity: "3", x: "0" };
  const r = new Demo(path);
  r.commit("ada", 50, "Player prefab", {
    "ProjectSettings/ProjectVersion.txt": "m_EditorVersion: 6000.0.32f1\n",
    "ProjectSettings/EditorSettings.asset": "%YAML 1.1\n--- !u!159 &1\nEditorSettings:\n  m_SerializationMode: 2\n",
    "Assets/Scripts/PlayerController.cs": player({ speed: "6", jump: "10", maxJumps: "2" }),
    "Assets/Scripts/PlayerController.cs.meta": meta(SCRIPT_GUID),
    "Assets/Prefabs/Player.prefab": prefab(base),
  });
  r.git("checkout", "-q", "-b", "feature/floaty-jump");
  r.commit("grace", 20, "Floaty jump: less gravity, more air control", {
    "Assets/Prefabs/Player.prefab": prefab({ ...base, jump: "9", air: "0.8", gravity: "2.2", coyote: "0.15" }),
  });
  r.git("checkout", "-q", "main");
  r.commit("ada", 12, "Faster, higher player after playtest", {
    "Assets/Prefabs/Player.prefab": prefab({ ...base, speed: "7.5", jump: "10.5", gravity: "3.4", x: "-2" }),
  });
  r.publish();
  return path;
}

const WORDS = {
  verb: ["Fix", "Add", "Tune", "Speed up", "Clean up", "Rework", "Move", "Split", "Cache", "Guard"],
  thing: [
    "enemy spawner",
    "save slots",
    "audio mixer",
    "level streaming",
    "shader variants",
    "input rebinding",
    "minimap",
    "dialogue UI",
    "particle pools",
    "lightmap bake",
    "inventory grid",
    "netcode tick",
    "camera shake",
    "loading screen",
    "achievements",
  ],
  tail: ["", "", "", " on consoles", " for big levels", " after review", " in the editor", " (QA)", " on low-end phones"],
};

/** A big history written with fast-import: `commits` commits, a feature branch merged every 24, a tag every 1,000. */
export function bigRepo(path: string, commits: number): string {
  const r = new Demo(path);
  const people = Object.values(AUTHORS);
  const lines: string[] = [];
  let mark = 0;
  let time = Math.floor(Date.now() / 1000) - commits * 600;
  let n = 0;
  const message = () => {
    n++;
    return `${WORDS.verb[n % 10]} ${WORDS.thing[(n * 7) % 15]}${WORDS.tail[(n * 3) % 9]}`;
  };
  const commit = (ref: string, parents: number[]) => {
    mark++;
    time += 600;
    const who = people[(mark * 7 + (mark >> 3)) % people.length];
    const msg = message();
    lines.push(`commit ${ref}`, `mark :${mark}`, `author ${who} ${time} +0100`, `committer ${who} ${time} +0100`);
    lines.push(`data ${Buffer.byteLength(msg)}`, msg);
    parents.forEach((p, i) => lines.push(`${i === 0 ? "from" : "merge"} :${p}`));
    lines.push(`M 644 inline src/f${mark % 211}.cs`, `data ${String(mark).length}`, String(mark), "");
    return mark;
  };
  let head = commit("refs/heads/main", []);
  let made = 1;
  let tags = 0;
  let sides = 0;
  while (made < commits) {
    // Near the top, feature branches start more often and stay open; the others are merged and their ref reused.
    const open = commits - made < 40;
    if ((made % 24 === 0 || (open && made % 5 === 0)) && commits - made > 6) {
      const branch = open ? `refs/heads/feature/${WORDS.thing[sides++ % 15].replaceAll(" ", "-")}` : "refs/heads/merged-side";
      let side = head;
      for (let i = 0; i < 4; i++) {
        side = commit(branch, [side]);
        head = i % 2 ? commit("refs/heads/main", [head]) : head;
      }

      if (!open) {
        head = commit("refs/heads/main", [head, side]);
      }
      made += open ? 6 : 7;
    } else {
      head = commit("refs/heads/main", [head]);
      made++;
    }

    if (Math.floor(made / 1000) > tags) {
      tags++;
      lines.push(`reset refs/tags/v0.${tags}.0`, `from :${head}`, "");
    }
  }
  execFileSync("git", ["fast-import", "--quiet"], { cwd: r.path, input: lines.join("\n") + "\n", maxBuffer: 1 << 30 });
  r.git("checkout", "-q", "-f", "main");
  r.git("update-ref", "-d", "refs/heads/merged-side");
  r.publish();
  return path;
}

if (import.meta.main) {
  const [kind, path] = process.argv.slice(2);
  const make = { skyhop, prefabs: skyhopPrefabs, big: (p: string) => bigRepo(p, 50_000) }[kind ?? ""];
  if (!make || !path) {
    console.error("usage: node e2e/demo.ts <skyhop|prefabs|big> <empty folder>");
    process.exit(2);
  }
  console.log(make(path));
}
