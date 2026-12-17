import { emit } from "@tauri-apps/api/event";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as api from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { acquireRepoEvents, registerRepo } from "./events";

describe("repo event dispatcher", () => {
  const cleanups: (() => void)[] = [];
  afterEach(() => {
    while (cleanups.length > 0) {
      cleanups.pop()!();
    }
    vi.restoreAllMocks();
  });

  it("shares a single listener per channel across tabs and routes by repoId", async () => {
    mockCommands({});
    const changedSpy = vi.spyOn(api, "onRepoChanged");
    const newsSpy = vi.spyOn(api, "onRepoNews");

    cleanups.push(acquireRepoEvents());
    cleanups.push(acquireRepoEvents());
    await vi.waitFor(() => {
      expect(changedSpy).toHaveBeenCalledTimes(1);
      expect(newsSpy).toHaveBeenCalledTimes(1);
    });

    const repo1Changed = vi.fn();
    const repo2Changed = vi.fn();
    const repo1News = vi.fn();
    const repo2News = vi.fn();
    cleanups.push(registerRepo(1, { onChanged: repo1Changed, onNews: repo1News }));
    cleanups.push(registerRepo(2, { onChanged: repo2Changed, onNews: repo2News }));

    await emit("repo-changed", { id: 2, changes: 7 });
    await emit("repo-news", { id: 1, kind: "checkingLocks" });

    expect(repo1Changed).not.toHaveBeenCalled();
    expect(repo2Changed).toHaveBeenCalledWith(7);
    expect(repo1News).toHaveBeenCalledWith({ id: 1, kind: "checkingLocks" });
    expect(repo2News).not.toHaveBeenCalled();
  });
});
