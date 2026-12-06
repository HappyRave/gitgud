import { afterEach, describe, expect, it } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cloneTask } from "./clone.svelte";

describe("CloneTask", () => {
  afterEach(clearMocks);

  it("cleans up running state when listener registration fails", async () => {
    mockIPC(() => {
      throw new Error("listener setup failed");
    });
    await expect(
      cloneTask.run({
        url: "https://example.invalid/repo.git",
        dest: "C:/work/repo",
        folderPath: null,
        longPaths: false,
        lfsPartial: false,
      }),
    ).rejects.toThrow("listener setup failed");
    expect(cloneTask.running).toBeNull();
    expect(cloneTask.progress).toBeNull();
  });
});
