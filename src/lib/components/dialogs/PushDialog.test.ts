import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { PushInfo } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import PushDialog from "./PushDialog.svelte";

const INFO: PushInfo = {
  branch: "main",
  remote: "origin",
  remoteBranch: "main",
  upstream: "origin/main",
  upstreamId: "a".repeat(40),
  ahead: 1,
  behind: 1,
  needsForce: true,
  commits: [{ shortId: "ccccccc", subject: "tip commit" }],
  remotes: ["origin", "backup"],
  prUrl: null,
};

function setup(answer: (remote: string | null | undefined) => PushInfo | Promise<PushInfo>) {
  mockCommands({ push_info: ({ remote }) => answer(remote) });
  const onpush = vi.fn();
  render(PushDialog, { repoId: 1, onpush, oncancel: vi.fn() });
  return onpush;
}

describe("PushDialog", () => {
  it("force-pushes only over the commit it showed", async () => {
    const onpush = setup(() => INFO);
    await fireEvent.click(await screen.findByRole("button", { name: "Force-push with lease" }));
    expect(onpush).toHaveBeenCalledWith(expect.objectContaining({ remoteBranch: "main", lease: "a".repeat(40) }));
  });

  it("never forces onto another branch typed in, and shows nothing about the first one", async () => {
    const onpush = setup(() => INFO);
    await fireEvent.input(await screen.findByLabelText("Target branch"), { target: { value: "release" } });
    expect(screen.queryByText("tip commit")).toBeNull();
    expect(screen.queryByRole("checkbox", { name: /force-with-lease/ })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Push" }));
    expect(onpush).toHaveBeenCalledWith(expect.objectContaining({ remoteBranch: "release", lease: null }));
  });

  it("publishes a branch with no commit of its own", async () => {
    const onpush = setup(() => ({ ...INFO, upstream: null, upstreamId: null, ahead: 0, behind: 0, needsForce: false, commits: [] }));
    expect(await screen.findByLabelText("Target branch")).toBeInTheDocument();
    expect(screen.queryByText(/Nothing new to push/)).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Publish branch" }));
    expect(onpush).toHaveBeenCalledWith(expect.objectContaining({ setUpstream: true, lease: null }));
  });

  it("pushes nowhere while another remote is being read", async () => {
    setup((remote) => (remote === "backup" ? new Promise<PushInfo>(() => {}) : INFO));
    await fireEvent.change(await screen.findByLabelText("Remote"), { target: { value: "backup" } });
    expect(screen.getByRole("button", { name: /Publish branch|push/i })).toBeDisabled();
  });
});
