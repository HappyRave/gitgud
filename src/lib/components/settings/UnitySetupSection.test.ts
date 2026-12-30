import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { UnityRepoSetupStatus } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import UnitySetupSection from "./UnitySetupSection.svelte";

const READY: UnityRepoSetupStatus = {
  isUnity: true,
  hasGitignore: true,
  gitignoreMissing: [],
  hasGitattributes: true,
  gitattributesMissing: [],
  forceTextOk: true,
  serializationMode: 2,
};

const fix = () => screen.queryByRole("button", { name: "Fix Unity .gitignore / .gitattributes" });

describe("UnitySetupSection", () => {
  it("has nothing to fix in a project set up right", () => {
    render(UnitySetupSection, { repoId: 3, setup: READY, onerror: vi.fn() });
    expect(screen.getByText(/Force Text/)).toBeInTheDocument();
    expect(fix()).toBeNull();
  });

  it("names what's missing and fixes only the file that lacks it", async () => {
    const calls = mockCommands({ unity_repo_setup: () => READY });
    const setup = { ...READY, gitignoreMissing: ["Library/", "Temp/"], forceTextOk: false, serializationMode: 0 };
    render(UnitySetupSection, { repoId: 3, setup, onerror: vi.fn() });
    expect(screen.getByText("Missing Library/, Temp/")).toBeInTheDocument();
    expect(screen.getByText(/Mode 0 — set Asset Serialization to Force/)).toBeInTheDocument();

    await fireEvent.click(fix()!);
    await vi.waitFor(() => expect(fix()).toBeNull());
    expect(calls).toEqual([{ cmd: "unity_repo_setup", args: { id: 3, apply: { writeGitignore: true, writeGitattributes: false } } }]);
  });

  it.each([
    [["*.unity"], "Missing 1 standard rule"],
    [["*.unity", "*.prefab"], "Missing 2 standard rules"],
  ])("counts the missing .gitattributes rules: %j", (gitattributesMissing, text) => {
    render(UnitySetupSection, { repoId: 3, setup: { ...READY, gitattributesMissing }, onerror: vi.fn() });
    expect(screen.getByText(text)).toBeInTheDocument();
  });

  it("reports a fix that failed and leaves it on offer", async () => {
    mockCommands({
      unity_repo_setup: () => {
        throw ".gitattributes is read-only";
      },
    });
    const onerror = vi.fn();
    render(UnitySetupSection, { repoId: 3, setup: { ...READY, gitattributesMissing: ["*.unity"] }, onerror });
    await fireEvent.click(fix()!);
    await vi.waitFor(() => expect(onerror).toHaveBeenCalledWith(expect.stringContaining(".gitattributes is read-only")));
    expect(fix()).toBeEnabled();
  });
});
