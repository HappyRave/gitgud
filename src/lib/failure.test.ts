import { describe, expect, it } from "vitest";
import { call } from "$lib/api/client";
import { Failure, failure, refusal } from "./failure";
import { mockCommands } from "./test/ipc";

describe("failure", () => {
  it("keeps a command's kind and details, and reads as its message", async () => {
    mockCommands({
      checkout: () => {
        throw { kind: "editsInTheWay", files: ["a.cs"], message: "error: your local changes…" };
      },
    });
    const err = await call("checkout", { id: 1, branch: "x" }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(Failure);
    expect(err).toMatchObject({ kind: "editsInTheWay", files: ["a.cs"] });
    expect(String(err)).toBe("error: your local changes…");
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
    expect((await refusal(new Response("", { status: 500 }))).message).toBe("500");
  });
});
