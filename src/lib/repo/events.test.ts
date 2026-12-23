import { emit } from "@tauri-apps/api/event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import { followRepoChanges, followRepoNews, registerRepo } from "./events";

describe("repo event dispatcher", () => {
  const cleanups: (() => void)[] = [];
  afterEach(() => {
    while (cleanups.length > 0) {
      cleanups.pop()!();
    }
  });

  it("routes each event to the repo it is about, until that one is gone", async () => {
    mockCommands({});
    cleanups.push(await followRepoChanges(), await followRepoNews());

    const repo1Changed = vi.fn();
    const repo2Changed = vi.fn();
    const repo1News = vi.fn();
    const repo2News = vi.fn();
    cleanups.push(registerRepo(1, { onChanged: repo1Changed, onNews: repo1News }));
    const leave = registerRepo(2, { onChanged: repo2Changed, onNews: repo2News });

    await emit("repo-changed", { id: 2, changes: 7 });
    await emit("repo-news", { id: 1, kind: "checkingLocks" });

    expect(repo1Changed).not.toHaveBeenCalled();
    expect(repo2Changed).toHaveBeenCalledWith(7);
    expect(repo1News).toHaveBeenCalledWith({ id: 1, kind: "checkingLocks" });
    expect(repo2News).not.toHaveBeenCalled();

    leave();
    await emit("repo-changed", { id: 2, changes: 8 });
    expect(repo2Changed).toHaveBeenCalledTimes(1);
  });
});
