import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { FileDiff, ProposalSummary } from "$lib/api";
import { prefs, setApproveCommits } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import ProposalView from "./ProposalView.svelte";

const PROPOSAL: ProposalSummary = {
  id: "p-1",
  commitId: "a".repeat(40),
  shortCommit: "aaaaaaa",
  baseId: "b".repeat(40),
  message: "Tune boat steering damping",
  why: "Reduces oscillation at high speed",
  agent: "claude-code",
  status: "pending",
  createdAt: 1_700_000_000,
  updatedAt: 1_700_000_000,
  files: ["Assets/Scripts/Engine.cs", "Assets/Scripts/Steering.cs"],
  riskFlags: [
    {
      kind: "missingMeta",
      path: "Assets/Scripts/Engine.cs",
      detail: "Missing companion .meta file",
    },
  ],
  comments: [],
  headMoved: true,
  staged: false,
};

const diffOf = (path: string): FileDiff => ({
  path,
  binary: false,
  hunks: [
    {
      oldStart: 1,
      oldLines: 1,
      newStart: 1,
      newLines: 1,
      lines: [{ kind: "added", old: null, new: 1, text: `change in ${path}` }],
    },
  ],
});

function setup(proposal: ProposalSummary = PROPOSAL, staged = 0) {
  const calls = mockCommands({
    file_diff: ({ path }) => diffOf(path),
  });
  const onapprove = vi.fn();
  const onrequestchanges = vi.fn(() => Promise.resolve(true));
  const onreject = vi.fn();
  const onclose = vi.fn();
  const view = render(ProposalView, {
    repoId: 3,
    proposal,
    staged,
    onapprove,
    onrequestchanges,
    onreject,
    onclose,
  });
  return { calls, onapprove, onrequestchanges, onreject, onclose, view };
}

describe("ProposalView", () => {
  it("reads a proposal's first diff once, also when it takes another's place", async () => {
    const { calls, view } = setup();
    const read = () => calls.filter((c) => c.cmd === "file_diff").map((c) => (c.args as { path: string }).path);
    await screen.findByRole("region", { name: "Diff of Assets/Scripts/Engine.cs" });
    expect(read()).toEqual(["Assets/Scripts/Engine.cs"]);
    await view.rerender({ proposal: { ...PROPOSAL, id: "p-2", files: ["Docs/readme.md"], riskFlags: [] } });
    expect(await screen.findByRole("region", { name: "Diff of Docs/readme.md" })).toHaveTextContent("change in Docs/readme.md");
    expect(read()).toEqual(["Assets/Scripts/Engine.cs", "Docs/readme.md"]);
  });

  it("loads the first file diff, shows rationale and risk flags, and switches files", async () => {
    const { calls } = setup();

    expect(screen.getByText(/Reduces oscillation at high speed/)).toBeInTheDocument();
    expect(screen.getByText(/Missing companion \.meta file/)).toBeInTheDocument();
    expect(screen.getByText("HEAD moved — will replay")).toBeInTheDocument();
    expect(await screen.findByRole("region", { name: "Diff of Assets/Scripts/Engine.cs" })).toHaveTextContent(
      "change in Assets/Scripts/Engine.cs",
    );
    expect(calls).toContainEqual({
      cmd: "file_diff",
      args: { id: 3, target: { kind: "proposal", proposalId: "p-1" }, path: "Assets/Scripts/Engine.cs" },
    });

    await fireEvent.click(screen.getByRole("button", { name: /Steering\.cs/ }));
    expect(await screen.findByRole("region", { name: "Diff of Assets/Scripts/Steering.cs" })).toHaveTextContent(
      "change in Assets/Scripts/Steering.cs",
    );
  });

  it("keeps the lines of a message with a body", async () => {
    const message = "Improve steering\n\nThe boat drifted at low speed.";
    const { onapprove } = setup({ ...PROPOSAL, message });

    const msg = screen.getByLabelText("Proposal commit message") as HTMLTextAreaElement;
    expect(msg.value).toBe(message);
    expect(msg.rows).toBe(3);
    await fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    expect(onapprove.mock.calls[0][0]).toBe(message);
  });

  it("commits right away only when ticked, and remembers it", async () => {
    const { onapprove } = setup();
    const now = screen.getByRole("checkbox", { name: "Commit right away" });
    expect(now).not.toBeChecked();
    await fireEvent.click(now);
    await fireEvent.click(screen.getByRole("button", { name: "Approve & commit" }));
    expect(onapprove).toHaveBeenLastCalledWith(PROPOSAL.message, PROPOSAL.files, true);

    cleanup();
    const again = setup();
    expect(screen.getByRole("checkbox", { name: "Commit right away" })).toBeChecked();
    await fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });
    expect(again.onapprove).toHaveBeenCalledWith(PROPOSAL.message, PROPOSAL.files, true);
  });

  it("only stages while other files are staged, and says why", async () => {
    setApproveCommits(true);
    const { onapprove } = setup(PROPOSAL, 2);
    const now = screen.getByRole("checkbox", { name: "Commit right away · unstage your 2 files first" });
    expect(now).toBeDisabled();
    expect(now).not.toBeChecked();
    await fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    expect(onapprove).toHaveBeenCalledWith(PROPOSAL.message, PROPOSAL.files, false);
    expect(prefs.approveCommits).toBe(true);
  });

  it("submits edited message and selected file paths on approve", async () => {
    const { onapprove } = setup();

    const msg = screen.getByLabelText("Proposal commit message") as HTMLInputElement;
    await fireEvent.input(msg, { target: { value: "Improve steering stability" } });

    const firstCheckbox = screen.getByLabelText("Include Assets/Scripts/Engine.cs");
    await fireEvent.click(firstCheckbox);

    await fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    expect(onapprove).toHaveBeenCalledWith("Improve steering stability", ["Assets/Scripts/Steering.cs"], false);
  });

  it("submits request-changes feedback and supports reject", async () => {
    const { onrequestchanges, onreject } = setup();

    const input = screen.getByLabelText("Change request feedback") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "Include Engine.cs.meta too" } });
    await fireEvent.click(screen.getByRole("button", { name: "Request changes" }));

    expect(onrequestchanges).toHaveBeenCalledWith("Include Engine.cs.meta too");
    await waitFor(() => expect(input.value).toBe(""));

    await fireEvent.click(screen.getByRole("button", { name: "Reject" }));
    expect(onreject).toHaveBeenCalledTimes(1);
  });

  it("keeps the feedback that couldn't be sent, and sends it once", async () => {
    const { onrequestchanges } = setup();
    let answer = (_sent: boolean) => {};
    onrequestchanges.mockImplementation(() => new Promise<boolean>((resolve) => (answer = resolve)));
    const input = screen.getByLabelText("Change request feedback") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "Include the meta" } });
    await fireEvent.keyDown(input, { key: "Enter" });
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(onrequestchanges).toHaveBeenCalledTimes(1);
    answer(false);
    await waitFor(() => expect(screen.getByRole("button", { name: "Request changes" })).toBeEnabled());
    expect(input.value).toBe("Include the meta");
  });

  it("approves, sends feedback and rejects from the keyboard", async () => {
    const { onapprove, onrequestchanges, onreject } = setup();
    const input = screen.getByLabelText("Change request feedback") as HTMLInputElement;

    await fireEvent.keyDown(window, { key: "R", ctrlKey: true, shiftKey: true });
    expect(input).toHaveFocus();
    expect(onrequestchanges).not.toHaveBeenCalled();
    await fireEvent.input(input, { target: { value: "Include the meta" } });
    await fireEvent.keyDown(input, { key: "R", ctrlKey: true, shiftKey: true });
    expect(onrequestchanges).toHaveBeenCalledWith("Include the meta");

    input.blur();
    await fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });
    expect(onapprove).toHaveBeenCalledWith(PROPOSAL.message, PROPOSAL.files, false);
    await fireEvent.keyDown(window, { key: "X", ctrlKey: true, shiftKey: true });
    expect(onreject).toHaveBeenCalledTimes(1);
  });

  it("walks the files with the arrows and leaves one out with Space", async () => {
    const { onapprove } = setup();
    const [engine, steering] = PROPOSAL.files;
    const shown = (path: string) => screen.findByRole("region", { name: `Diff of ${path}` });
    await shown(engine);

    await fireEvent.keyDown(document.body, { key: "ArrowDown" });
    await shown(steering);
    await fireEvent.keyDown(document.body, { key: "ArrowDown" });
    await fireEvent.keyDown(document.body, { key: " " });
    expect(screen.getByLabelText(`Include ${steering}`)).not.toBeChecked();
    await fireEvent.keyDown(document.body, { key: "ArrowUp" });
    await shown(engine);

    await fireEvent.keyDown(document.body, { key: "Enter", ctrlKey: true });
    expect(onapprove).toHaveBeenCalledWith(PROPOSAL.message, [engine], false);
  });

  it("ignores Ctrl+Enter and Ctrl+Shift+X while suspended", async () => {
    mockCommands({ file_diff: ({ path }) => diffOf(path) });
    const onapprove = vi.fn();
    const onreject = vi.fn();
    render(ProposalView, {
      repoId: 3,
      proposal: PROPOSAL,
      suspended: true,
      onapprove,
      onrequestchanges: vi.fn(),
      onreject,
      onclose: vi.fn(),
    });

    await fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });
    await fireEvent.keyDown(window, { key: "X", ctrlKey: true, shiftKey: true });

    expect(onapprove).not.toHaveBeenCalled();
    expect(onreject).not.toHaveBeenCalled();
  });
});
