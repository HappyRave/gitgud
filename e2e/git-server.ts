import { spawn } from "node:child_process";
import { createReadStream, statSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";

export interface Lock {
  path: string;
  owner: string;
  ours?: boolean;
}

interface Hit {
  at: number;
  repo: string;
  /** "fetch", "locks", "batch", "object", or the path of anything else. */
  what: string;
}

/**
 * Serves the bare repos of a folder over HTTP, with git-lfs downloads and locks, and keeps when
 * each was asked for what. It answers from the test's own process, so a git that the test
 * runs and waits for must use the bare repo's path instead.
 */
export class GitServer {
  readonly hits: Hit[] = [];
  /** Each repo's LFS locks, by its folder's name. */
  readonly locks = new Map<string, Lock[]>();
  /** Hangs up on every request, still noting it. */
  down = false;
  private readonly root: string;
  private readonly server = createServer((req, res) => {
    this.answer(req, res).catch((err) => {
      res.statusCode = 500;
      res.end(String(err));
    });
  });

  private constructor(root: string) {
    this.root = root;
  }

  static async start(root: string): Promise<GitServer> {
    const it = new GitServer(root);
    await new Promise<void>((done) => it.server.listen(0, "127.0.0.1", done));
    return it;
  }

  url(repo: string): string {
    return `http://127.0.0.1:${(this.server.address() as AddressInfo).port}/${repo}`;
  }

  /** When `repo` was asked for `what`, since `from`. */
  times(repo: string, what: string, from = 0): number[] {
    return this.hits.filter((h) => h.repo === repo && h.what === what && h.at >= from).map((h) => h.at);
  }

  stop() {
    this.server.close();
    this.server.closeAllConnections();
  }

  private async answer(req: IncomingMessage, res: ServerResponse) {
    const url = new URL(req.url ?? "/", "http://localhost");
    const [, repo, rest] = /^\/([^/]+)\/(.*)$/.exec(url.pathname) ?? [];
    const hit = (what: string) => this.hits.push({ at: Date.now(), repo, what });
    if (this.down) {
      hit("refused");
      req.destroy();
      return;
    }
    const oid = /^lfs-object\/([0-9a-f]{64})$/.exec(rest)?.[1];
    if (oid) {
      hit("object");
      const file = this.object(repo, oid);
      res.setHeader("Content-Length", statSync(file).size);
      createReadStream(file).pipe(res);
    } else if (rest === "info/lfs/objects/batch") {
      hit("batch");
      const { objects } = JSON.parse(await body(req)) as { objects: { oid: string; size: number }[] };
      lfsJson(res, {
        transfer: "basic",
        objects: objects.map((o) => ({ ...o, actions: { download: { href: `${this.url(repo)}/lfs-object/${o.oid}` } } })),
      });
    } else if (rest === "info/lfs/locks/verify") {
      hit("locks");
      await body(req);
      const all = (this.locks.get(repo) ?? []).map((l, i) => ({
        id: String(i + 1),
        path: l.path,
        locked_at: "2026-12-16T09:00:00Z",
        owner: { name: l.owner },
        ours: l.ours ?? false,
      }));
      lfsJson(res, { ours: all.filter((l) => l.ours), theirs: all.filter((l) => !l.ours) });
    } else {
      hit(url.search === "?service=git-upload-pack" ? "fetch" : rest);
      this.backend(req, res, url);
    }
  }

  private object(repo: string, oid: string): string {
    return join(this.root, repo, "lfs", "objects", oid.slice(0, 2), oid.slice(2, 4), oid);
  }

  private backend(req: IncomingMessage, res: ServerResponse, url: URL) {
    const git = spawn("git", ["http-backend"], {
      env: {
        ...process.env,
        GIT_PROJECT_ROOT: this.root,
        GIT_HTTP_EXPORT_ALL: "1",
        GIT_PROTOCOL: String(req.headers["git-protocol"] ?? ""),
        REQUEST_METHOD: req.method,
        PATH_INFO: url.pathname,
        QUERY_STRING: url.search.slice(1),
        CONTENT_TYPE: req.headers["content-type"] ?? "",
        HTTP_CONTENT_ENCODING: String(req.headers["content-encoding"] ?? ""),
      },
      stdio: ["pipe", "pipe", "inherit"],
    });
    req.pipe(git.stdin);
    const out: Buffer[] = [];
    git.stdout.on("data", (chunk: Buffer) => out.push(chunk));
    git.on("close", () => {
      const all = Buffer.concat(out);
      const end = all.indexOf("\r\n\r\n");
      for (const line of all.subarray(0, end).toString("latin1").split("\r\n")) {
        const [name, value] = line.split(/:\s*/, 2);
        if (name === "Status") {
          res.statusCode = Number.parseInt(value, 10);
        } else if (value) {
          res.setHeader(name, value);
        }
      }
      res.end(all.subarray(end + 4));
    });
  }
}

async function body(req: IncomingMessage): Promise<string> {
  const chunks: Buffer[] = [];
  for await (const chunk of req) {
    chunks.push(chunk as Buffer);
  }
  return Buffer.concat(chunks).toString("utf8");
}

function lfsJson(res: ServerResponse, value: unknown) {
  res.setHeader("Content-Type", "application/vnd.git-lfs+json");
  res.end(JSON.stringify(value));
}
