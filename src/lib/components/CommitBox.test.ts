import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CommitOptions } from "$lib/api";
import { setCommitHistory } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import CommitBox from "./CommitBox.svelte";

const box = () => screen.getByRole("textbox", { name: "Commit message" });
const button = () => screen.getByRole("button", { name: /^(?:Commit(?: \d+ files?)?|Amend(?: .+)?)$/ });

function setup(props: {
  repoId?: number;
  root?: string;
  staged: number;
  busy?: boolean;
  oncommit?: (m: string, options?: CommitOptions) => Promise<void>;
}) {
  const oncommit = vi.fn(props.oncommit ?? (async () => {}));
  render(CommitBox, { root: "C:/a", ...props, oncommit });
  return oncommit;
}

describe("CommitBox", () => {
  it("names how many files will be committed", () => {
    setup({ staged: 2 });
    expect(button()).toHaveTextContent("Commit 2 files");
  });

  it("is disabled until something is staged and a message is typed", async () => {
    setup({ staged: 0 });
    expect(button()).toBeDisabled();
    await fireEvent.input(box(), { target: { value: "msg" } });
    expect(button()).toBeDisabled();
  });

  it("ignores a whitespace-only message", async () => {
    setup({ staged: 1 });
    await fireEvent.input(box(), { target: { value: "  \n " } });
    expect(button()).toBeDisabled();
  });

  it("commits the message as typed and clears it", async () => {
    const oncommit = setup({ staged: 1 });
    await fireEvent.input(box(), { target: { value: "Subject\n\nBody" } });

    await fireEvent.click(button());

    expect(oncommit).toHaveBeenCalledWith("Subject\n\nBody");
    expect(box()).toHaveValue("");
  });

  it("commits on Ctrl+Enter", async () => {
    const oncommit = setup({ staged: 1 });
    await fireEvent.input(box(), { target: { value: "quick" } });

    await fireEvent.keyDown(box(), { key: "Enter", ctrlKey: true });

    expect(oncommit).toHaveBeenCalledWith("quick");
  });

  it("keeps the message when the commit fails", async () => {
    setup({
      staged: 1,
      oncommit: async () => {
        throw new Error("hook rejected");
      },
    });
    await fireEvent.input(box(), { target: { value: "keep me" } });

    await fireEvent.click(button());

    expect(box()).toHaveValue("keep me");
  });

  it("does nothing while busy", async () => {
    const oncommit = setup({ staged: 1, busy: true });
    await fireEvent.input(box(), { target: { value: "wait" } });

    await fireEvent.keyDown(box(), { key: "Enter", ctrlKey: true });

    expect(button()).toBeDisabled();
    expect(oncommit).not.toHaveBeenCalled();
  });

  it("amends HEAD with zero staged files, prefilling last commit message and resetting after commit", async () => {
    const calls = mockCommands({ head_commit_message: () => "previous subject" });
    const oncommit = setup({ repoId: 4, staged: 0 });

    await fireEvent.click(screen.getByRole("button", { name: "Commit options" }));
    await fireEvent.click(screen.getByLabelText("Amend"));

    await vi.waitFor(() => expect(box()).toHaveValue("previous subject"));
    expect(calls).toEqual([{ cmd: "head_commit_message", args: { id: 4 } }]);
    expect(button()).toHaveTextContent("Amend last commit");
    expect(button()).toBeEnabled();

    await fireEvent.click(button());

    expect(oncommit).toHaveBeenCalledWith("previous subject", {
      amend: true,
      signoff: false,
      noVerify: false,
    });
    expect(box()).toHaveValue("");
    expect(button()).toHaveTextContent("Commit");
  });

  it("leaves the box empty when Amend is unticked before the last message arrives", async () => {
    let answer: (message: string) => void = () => {};
    mockCommands({ head_commit_message: () => new Promise<string>((resolve) => (answer = resolve)) });
    setup({ repoId: 4, staged: 1 });

    await fireEvent.click(screen.getByRole("button", { name: "Commit options" }));
    await fireEvent.click(screen.getByLabelText("Amend"));
    await fireEvent.click(screen.getByLabelText("Amend"));
    answer("previous subject");
    await new Promise((r) => setTimeout(r, 0));

    expect(box()).toHaveValue("");
  });

  it("passes signoff and noVerify flags when toggled", async () => {
    const oncommit = setup({ staged: 1 });
    await fireEvent.input(box(), { target: { value: "signed msg" } });

    await fireEvent.click(screen.getByRole("button", { name: "Commit options" }));
    await fireEvent.click(screen.getByLabelText(/Sign-off/));
    await fireEvent.click(screen.getByLabelText(/Skip hooks/));
    expect(screen.getByText("sign-off")).toBeInTheDocument();
    expect(screen.getByText("no-verify")).toBeInTheDocument();

    await fireEvent.click(button());

    expect(oncommit).toHaveBeenCalledWith("signed msg", {
      amend: false,
      signoff: true,
      noVerify: true,
    });
  });

  it("drafts a commit message via ondraft when staged files exist", async () => {
    const ondraft = vi.fn(async () => "Tune steering curve");
    render(CommitBox, { root: "C:/a", staged: 2, oncommit: vi.fn(async () => {}), ondraft });

    const btn = screen.getByRole("button", { name: "Draft" });
    await fireEvent.click(btn);

    expect(ondraft).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(box()).toHaveValue("Tune steering curve"));
  });

  it("keeps the typed message per repo when the box is closed and reopened", async () => {
    const first = render(CommitBox, { root: "C:/a", repoId: 31, staged: 1, oncommit: vi.fn(async () => {}) });
    await fireEvent.input(box(), { target: { value: "half written" } });
    first.unmount();

    render(CommitBox, { root: "C:/a", repoId: 32, staged: 1, oncommit: vi.fn(async () => {}) });
    expect(box()).toHaveValue("");
    cleanup();

    render(CommitBox, { root: "C:/a", repoId: 31, staged: 1, oncommit: vi.fn(async () => {}) });
    expect(box()).toHaveValue("half written");
  });

  it("forgets the kept message once committed", async () => {
    const first = render(CommitBox, { root: "C:/a", repoId: 33, staged: 1, oncommit: vi.fn(async () => {}) });
    await fireEvent.input(box(), { target: { value: "done" } });
    await fireEvent.click(button());
    first.unmount();

    render(CommitBox, { root: "C:/a", repoId: 33, staged: 1, oncommit: vi.fn(async () => {}) });
    expect(box()).toHaveValue("");
  });

  describe("message history", () => {
    beforeEach(() => localStorage.clear());

    async function commit(message: string) {
      await fireEvent.input(box(), { target: { value: message } });
      await fireEvent.click(button());
    }
    const up = () => fireEvent.keyDown(box(), { key: "ArrowUp" });
    const down = () => fireEvent.keyDown(box(), { key: "ArrowDown" });

    it("walks sent messages newest first with Up and back to the typed text with Down", async () => {
      setup({ staged: 1 });
      await commit("first");
      await commit("second");
      await fireEvent.input(box(), { target: { value: "typing" } });

      await up();
      await vi.waitFor(() => expect(box()).toHaveValue("second"));
      await up();
      await vi.waitFor(() => expect(box()).toHaveValue("first"));
      await up();
      expect(box()).toHaveValue("first");
      await down();
      await vi.waitFor(() => expect(box()).toHaveValue("second"));
      await down();
      await vi.waitFor(() => expect(box()).toHaveValue("typing"));
      await down();
      expect(box()).toHaveValue("typing");
    });

    it("moves the caret inside a multi-line message before recalling", async () => {
      setup({ staged: 1 });
      await commit("older");
      await fireEvent.input(box(), { target: { value: "line one\nline two" } });
      const area = box() as HTMLTextAreaElement;
      area.setSelectionRange(area.value.length, area.value.length);

      await up();
      expect(area).toHaveValue("line one\nline two");

      area.setSelectionRange(2, 2);
      await up();
      await vi.waitFor(() => expect(area).toHaveValue("older"));
    });

    it("keeps each message once, last use first, and survives a new box", async () => {
      setup({ staged: 1 });
      await commit("a");
      await commit("b");
      await commit("a");
      cleanup();

      setup({ staged: 1 });
      await up();
      await vi.waitFor(() => expect(box()).toHaveValue("a"));
      await up();
      await vi.waitFor(() => expect(box()).toHaveValue("b"));
      await up();
      expect(box()).toHaveValue("b");
    });

    it("recalls every repo's messages, or only this repo's when set to per repo", async () => {
      setup({ staged: 1, root: "C:/a" });
      await commit("in a");
      cleanup();
      setup({ staged: 1, root: "C:/b" });
      await commit("in b");

      await up();
      await vi.waitFor(() => expect(box()).toHaveValue("in b"));
      await up();
      await vi.waitFor(() => expect(box()).toHaveValue("in a"));
      cleanup();

      setCommitHistory("repo");
      try {
        setup({ staged: 1, root: "C:/b" });
        await up();
        await vi.waitFor(() => expect(box()).toHaveValue("in b"));
        await up();
        expect(box()).toHaveValue("in b");
      } finally {
        setCommitHistory("global");
      }
    });
  });
});
