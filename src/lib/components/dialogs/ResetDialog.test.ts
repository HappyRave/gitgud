import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { Distance } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import ResetDialog from "./ResetDialog.svelte";

const COMMIT = "a".repeat(40);

function show(head_distance: () => Distance | Promise<Distance>) {
  const calls = mockCommands({ head_distance });
  const onreset = vi.fn();
  render(ResetDialog, { repoId: 1, branch: "main", commit: COMMIT, shortId: "aaaaaaa", subject: "Tweak", onreset, oncancel: vi.fn() });
  return { calls, onreset };
}

const go = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name.replace(/[()]/g, "\\$&")}`) });

describe("ResetDialog", () => {
  it("fast-forwards by default to a commit that's ahead, and warns what a reset leaves behind", async () => {
    const { calls, onreset } = show(() => ({ ahead: 0, behind: 2 }));
    expect(go("Reset (mixed)")).toBeDisabled();

    expect(await screen.findByRole("radio", { name: /Fast-forward/ })).toBeChecked();
    expect(calls).toEqual([{ cmd: "head_distance", args: { id: 1, commit: COMMIT } }]);
    expect(screen.queryByText(/would revert/)).toBeNull();
    await vi.waitFor(() => expect(go("Fast-forward")).toHaveFocus());

    for (const mode of [/Soft/, /Mixed/]) {
      await fireEvent.click(screen.getByRole("radio", { name: mode }));
      expect(screen.getByText(/Files are not updated: committing them would revert 2 commits\./)).toBeInTheDocument();
    }
    await fireEvent.click(screen.getByRole("radio", { name: /Hard/ }));
    expect(screen.queryByText(/would revert/)).toBeNull();

    await fireEvent.click(screen.getByRole("radio", { name: /Fast-forward/ }));
    await fireEvent.click(go("Fast-forward"));
    expect(onreset).toHaveBeenCalledExactlyOnceWith("fastForward");
  });

  it("resets back as before, with Mixed first and no fast-forward", async () => {
    const { onreset } = show(() => ({ ahead: 3, behind: 0 }));
    await vi.waitFor(() => expect(go("Reset (mixed)")).toBeEnabled());
    expect(screen.getAllByRole("radio")).toHaveLength(3);
    expect(screen.queryByText(/would revert/)).toBeNull();
    await fireEvent.click(go("Reset (mixed)"));
    expect(onreset).toHaveBeenCalledExactlyOnceWith("mixed");
  });

  it("warns without a fast-forward when the branches have diverged", async () => {
    show(() => ({ ahead: 1, behind: 1 }));
    expect(await screen.findByText(/Files are not updated: committing them would revert 1 commit\./)).toBeInTheDocument();
    expect(screen.queryByRole("radio", { name: /Fast-forward/ })).toBeNull();
  });

  it("says when it can't compare, and still resets", async () => {
    const { onreset } = show(() => {
      throw "no such commit";
    });
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't compare aaaaaaa with main: no such commit");
    await vi.waitFor(() => expect(go("Reset (mixed)")).toBeEnabled());
    await fireEvent.click(go("Reset (mixed)"));
    expect(onreset).toHaveBeenCalledWith("mixed");
  });
});
