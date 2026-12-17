import { describe, expect, it } from "vitest";
import { call } from "$lib/api/client";
import { Failure, failure, refusal } from "./failure";
import { mockCommands } from "./test/ipc";

describe("failure", () => {
  it("keeps a command's kind and details, and reads as its message", async () => {
    mockCommands({
      branch_op: () => {
        throw { kind: "editsInTheWay", files: ["a.cs"], message: "error: your local changes…" };
      },
    });
    const err = await call("branch_op", { id: 1, op: { kind: "checkout", branch: "x" } }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(Failure);
    expect(err).toMatchObject({ kind: "editsInTheWay", files: ["a.cs"] });
    expect(String(err)).toBe("error: your local changes…");
  });

  it("names the job a network run failed in", async () => {
    mockCommands({
      fetch: () => {
        throw { kind: "unreachable", host: "github.com", job: 7, message: "Could not resolve host" };
      },
    });
    const err = await call("fetch", { id: 1 }).catch((e: unknown) => e);
    expect(err).toMatchObject({ kind: "unreachable", job: 7 });
    expect(failure("plain").job).toBeNull();
  });

  it("takes anything thrown, once", () => {
    const first = failure(new TypeError("x is undefined"));
    expect(first).toMatchObject({ kind: "other", message: "x is undefined" });
    expect(failure(first)).toBe(first);
    expect(failure("no updater here").message).toBe("no updater here");
  });

  it("tells a version that isn't downloaded from any other refusal", async () => {
    const missing = await refusal(new Response("t.png: this LFS version isn't downloaded", { status: 424 }));
    expect(missing).toMatchObject({ kind: "notDownloaded", message: "t.png: this LFS version isn't downloaded" });
    expect((await refusal(new Response("t.png is not in that version", { status: 404 }))).kind).toBe("other");
    expect(
      (
        await refusal(
          new Response("t.png is not in that version", {
            status: 404,
            headers: { "X-Gitgud-Error": "notInVersion" },
          }),
        )
      ).kind,
    ).toBe("notInVersion");
    expect((await refusal(new Response("", { status: 500 }))).message).toBe("500");
  });
});
