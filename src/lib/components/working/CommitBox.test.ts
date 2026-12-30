import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CommitOptions } from "$lib/api";
import { ProposedMessages } from "$lib/changes/proposedMessages.svelte";
import { Failure } from "$lib/failure";
import { setCommitHistory } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import CommitBox from "./CommitBox.svelte";

const box = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Commit message" });
const details = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Commit details" });
const PREVIOUS = { id: "a".repeat(40), message: "previous subject" };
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

  it("says what the commit still needs", async () => {
    setup({ staged: 2 });
    expect(screen.getByText("Write a summary to commit 2 files")).toBeInTheDocument();
    await fireEvent.input(box(), { target: { value: "msg" } });
    expect(screen.getByText("2 files staged")).toBeInTheDocument();
    expect(screen.queryByText(/Write a summary/)).not.toBeInTheDocument();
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

  describe("a commit that would undo earlier ones", () => {
    const reversions = [{ commit: "d".repeat(40), shortId: "ddddddd", subject: "Horde spawn", author: "JG", paths: ["Horde/A.cs", "Horde/B.cs"] }];
    const refusing = async (_: string, options?: CommitOptions) => {
      if (!options?.undoCommits) {
        throw new Failure("this commit would undo ddddddd", "undoesCommits", { reversions });
      }
    };
    const dialog = () => screen.findByRole("dialog", { name: "This commit undoes an earlier commit" });

    it("names them and their files, and keeps the message when cancelled", async () => {
      const oncommit = setup({ staged: 2, oncommit: refusing });
      await fireEvent.input(box(), { target: { value: "msg" } });
      await fireEvent.click(button());

      expect(await dialog()).toHaveTextContent(/It takes back what was done to these 2 files in:\s*Horde spawn\s*ddddddd · JG\s*Horde\/A\.cs\s*Horde\/B\.cs/);
      expect(screen.getByRole("button", { name: /^Cancel/ })).toHaveFocus();
      await fireEvent.click(screen.getByRole("button", { name: /^Cancel/ }));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(oncommit).toHaveBeenCalledTimes(1);
      expect(box()).toHaveValue("msg");
    });

    it("commits once confirmed, and asks again for the next one", async () => {
      const oncommit = setup({ staged: 2, oncommit: refusing });
      await fireEvent.input(box(), { target: { value: "msg" } });
      await fireEvent.click(button());
      await dialog();
      await fireEvent.click(screen.getByRole("button", { name: "Commit anyway" }));

      await vi.waitFor(() => expect(box()).toHaveValue(""));
      expect(oncommit).toHaveBeenLastCalledWith("msg", expect.objectContaining({ amend: false, undoCommits: true }));
      expect(screen.queryByRole("dialog")).toBeNull();

      await fireEvent.input(box(), { target: { value: "next" } });
      await fireEvent.click(button());
      await dialog();
    });
  });

  describe("one text over two fields", () => {
    const key = (el: HTMLElement, key: string) => fireEvent.keyDown(el, { key });

    it("Enter in the summary sends what follows the caret to the body, Backspace brings it back", async () => {
      const oncommit = setup({ staged: 1 });
      await fireEvent.input(box(), { target: { value: "Fix thrust and drag" } });
      box().setSelectionRange(10, 10);
      await key(box(), "Enter");
      await vi.waitFor(() => expect(details()).toHaveFocus());
      expect(box()).toHaveValue("Fix thrust");
      expect(details()).toHaveValue(" and drag");
      expect(details().selectionStart).toBe(0);

      await key(details(), "Backspace");
      await vi.waitFor(() => expect(box()).toHaveFocus());
      expect(box()).toHaveValue("Fix thrust and drag");
      expect(box().selectionStart).toBe(10);
      expect(details()).toHaveValue("");

      await key(box(), "Enter");
      await fireEvent.input(details(), { target: { value: "and drag" } });
      await fireEvent.keyDown(details(), { key: "Enter", ctrlKey: true });
      expect(oncommit).toHaveBeenCalledWith("Fix thrust\n\nand drag");
    });

    it("Delete at the summary's end pulls the body's first line up", async () => {
      setup({ staged: 1 });
      await fireEvent.input(box(), { target: { value: "one\n\n two\nthree" } });
      box().setSelectionRange(3, 3);
      await key(box(), "Delete");
      await vi.waitFor(() => expect(box()).toHaveValue("one two"));
      expect(details()).toHaveValue("three");
    });

    it("Down goes into the body, and a paste's other lines go on top of it", async () => {
      setup({ staged: 1 });
      await fireEvent.input(box(), { target: { value: "one\n\nbody" } });
      box().focus();
      await key(box(), "ArrowDown");
      await vi.waitFor(() => expect(details()).toHaveFocus());

      await fireEvent.input(box(), { target: { value: "new one\npasted" } });
      expect(box()).toHaveValue("new one");
      expect(details()).toHaveValue("pasted\nbody");
    });

    it("leaves an Enter that ends an IME composition alone", async () => {
      setup({ staged: 1 });
      await fireEvent.input(box(), { target: { value: "日本" } });
      await fireEvent.keyDown(box(), { key: "Enter", isComposing: true });
      expect(box()).toHaveValue("日本");
      expect(details()).not.toHaveFocus();
    });

    it("counts the summary and tints what runs past 72", async () => {
      const { container } = render(CommitBox, { root: "C:/a", staged: 1, oncommit: vi.fn(async () => {}) });
      expect(screen.queryByText(/ \/ 72$/)).toBeNull();
      await fireEvent.input(box(), { target: { value: "a".repeat(72) } });
      expect(screen.getByText("72 / 72")).not.toHaveClass("over");
      expect(container.querySelector("mark")).toHaveTextContent("");
      await fireEvent.input(box(), { target: { value: "a".repeat(72) + " tail" } });
      expect(screen.getByText("77 / 72")).toHaveClass("over");
      expect(container.querySelector("mark")).toHaveTextContent("tail");
    });
  });

  it("takes its height from its splitter", async () => {
    const { container } = render(CommitBox, { root: "C:/a", staged: 1, oncommit: vi.fn(async () => {}) });
    const height = () => (container.querySelector("form") as HTMLElement).style.getPropertyValue("--commit-h");
    expect(height()).toBe("124px");
    const line = screen.getByRole("separator", { name: "Resize commit box" });
    await fireEvent.keyDown(line, { key: "ArrowUp" });
    expect(height()).toBe("140px");
    await fireEvent.keyDown(line, { key: "Home" });
    expect(height()).toBe("124px");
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
    const calls = mockCommands({ head_commit_message: () => PREVIOUS });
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
      expected: PREVIOUS.id,
      signoff: false,
      noVerify: false,
    });
    expect(box()).toHaveValue("");
    expect(button()).toHaveTextContent("Commit");
  });

  it("names the commit it amends, and keeps a message already typed", async () => {
    mockCommands({ head_commit_message: () => PREVIOUS });
    const oncommit = setup({ repoId: 4, staged: 1 });
    await fireEvent.input(box(), { target: { value: "typed first" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit options" }));
    await fireEvent.click(screen.getByLabelText("Amend"));
    await new Promise((r) => setTimeout(r, 0));

    await fireEvent.click(button());
    expect(oncommit).toHaveBeenCalledWith("typed first", expect.objectContaining({ amend: true, expected: PREVIOUS.id }));
  });

  it("leaves the box empty when Amend is unticked before the last message arrives", async () => {
    let answer: (head: typeof PREVIOUS) => void = () => {};
    mockCommands({ head_commit_message: () => new Promise<typeof PREVIOUS>((resolve) => (answer = resolve)) });
    setup({ repoId: 4, staged: 1 });

    await fireEvent.click(screen.getByRole("button", { name: "Commit options" }));
    await fireEvent.click(screen.getByLabelText("Amend"));
    await fireEvent.click(screen.getByLabelText("Amend"));
    answer(PREVIOUS);
    await new Promise((r) => setTimeout(r, 0));

    expect(box()).toHaveValue("");
  });

  it("keeps what was typed while the commit ran", async () => {
    let finish: () => void = () => {};
    setup({ staged: 1, oncommit: () => new Promise<void>((r) => (finish = r)) });
    await fireEvent.input(box(), { target: { value: "first" } });
    await fireEvent.click(button());
    await fireEvent.input(box(), { target: { value: "the next one" } });
    finish();
    await new Promise((r) => setTimeout(r, 0));
    expect(box()).toHaveValue("the next one");
  });

  it("doesn't keep the old commit's message as a draft when the box goes away while amending", async () => {
    mockCommands({ head_commit_message: () => PREVIOUS });
    setup({ repoId: 4, root: "C:/amend", staged: 0 });
    await fireEvent.click(screen.getByRole("button", { name: "Commit options" }));
    await fireEvent.click(screen.getByLabelText("Amend"));
    await vi.waitFor(() => expect(box()).toHaveValue("previous subject"));
    cleanup();

    setup({ repoId: 4, root: "C:/amend", staged: 0 });
    expect(box()).toHaveValue("");
  });

  it("Esc closes the options and nothing else", async () => {
    const outer = vi.fn();
    window.addEventListener("keydown", outer);
    setup({ staged: 1 });
    await fireEvent.click(screen.getByRole("button", { name: "Commit options" }));
    await fireEvent.keyDown(screen.getByLabelText("Amend"), { key: "Escape" });
    expect(screen.queryByLabelText("Amend")).toBeNull();
    expect(outer).not.toHaveBeenCalled();
    window.removeEventListener("keydown", outer);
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

  it("offers a draft instead of putting it over what was typed meanwhile", async () => {
    let finish = (_: string) => {};
    const ondraft = () => new Promise<string>((resolve) => (finish = resolve));
    render(CommitBox, { root: "C:/a", staged: 2, oncommit: vi.fn(async () => {}), ondraft });

    await fireEvent.click(screen.getByRole("button", { name: "Draft" }));
    await fireEvent.input(box(), { target: { value: "my own words" } });
    finish("Tune steering curve");

    const use = await screen.findByRole("button", { name: "Use draft" });
    expect(box()).toHaveValue("my own words");
    await fireEvent.click(use);
    expect(box()).toHaveValue("Tune steering curve");
    expect(screen.getByRole("button", { name: "Draft" })).toBeInTheDocument();
  });

  describe("a proposal just staged", () => {
    const ACTION = "Approve proposal aaaaaaa";
    const TEXT = "Tune steering\n\nLess wobble.";
    const LEFT = { id: "p-1", shortCommit: "aaaaaaa" };
    const isIt = (m: { action: string }) => m.action === ACTION;
    const offer = () => screen.queryByRole("button", { name: "Use the proposal's" });

    function open(proposed: ProposedMessages, repoId: number) {
      return render(CommitBox, { repoId, root: "C:/a", staged: 1, proposed, oncommit: vi.fn(async () => {}) });
    }

    it("fills in an empty message once, and undoing takes it back", async () => {
      const proposed = new ProposedMessages();
      open(proposed, 41);
      proposed.add(LEFT, TEXT);
      await vi.waitFor(() => expect(box()).toHaveValue("Tune steering"));
      expect(details()).toHaveValue("Less wobble.");
      expect(offer()).toBeNull();

      proposed.undo(41, isIt);
      await vi.waitFor(() => expect(box()).toHaveValue(""));
      expect(details()).toHaveValue("");

      proposed.redo(ACTION);
      await vi.waitFor(() => expect(box()).toHaveValue("Tune steering"));
      await fireEvent.input(details(), { target: { value: "" } });
      await fireEvent.input(box(), { target: { value: "" } });
      expect(box()).toHaveValue("");
      expect(offer()).toBeNull();
    });

    it("keeps a message already typed, and offers the proposal's", async () => {
      const proposed = new ProposedMessages();
      open(proposed, 43);
      await fireEvent.input(box(), { target: { value: "my own words" } });
      proposed.add(LEFT, TEXT);
      await vi.waitFor(() => expect(offer()).not.toBeNull());
      expect(box()).toHaveValue("my own words");

      await fireEvent.click(offer()!);
      expect(box()).toHaveValue("Tune steering");
      expect(box()).toHaveFocus();
      expect(offer()).toBeNull();
    });

    it("leaves an edited message when the approval is undone", async () => {
      const proposed = new ProposedMessages();
      open(proposed, 44);
      proposed.add(LEFT, TEXT);
      await vi.waitFor(() => expect(box()).toHaveValue("Tune steering"));
      await fireEvent.input(box(), { target: { value: "Tune steering more" } });
      proposed.undo(44, isIt);
      await tick();
      expect(box()).toHaveValue("Tune steering more");
      expect(offer()).toBeNull();
    });

    it("takes the message back while the box is closed", async () => {
      const proposed = new ProposedMessages();
      open(proposed, 42);
      proposed.add(LEFT, TEXT);
      await vi.waitFor(() => expect(box()).toHaveValue("Tune steering"));
      cleanup();
      proposed.undo(42, isIt);
      open(proposed, 42);
      expect(box()).toHaveValue("");
    });
  });

  it("clears the message after a commit even when the history can't be saved", async () => {
    const full = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("full", "QuotaExceededError");
    });
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    setup({ staged: 1 });
    await fireEvent.input(box(), { target: { value: "landed" } });
    await fireEvent.click(button());

    await vi.waitFor(() => expect(box()).toHaveValue(""));
    expect(logged).toHaveBeenCalled();
    full.mockRestore();
    logged.mockRestore();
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
      await fireEvent.input(box(), { target: { value: "line one\nline two\nline three" } });
      expect(details()).toHaveFocus();
      expect(details()).toHaveValue("line two\nline three");

      await fireEvent.keyDown(details(), { key: "ArrowUp" });
      expect(details()).toHaveFocus();
      details().setSelectionRange(2, 2);
      await fireEvent.keyDown(details(), { key: "ArrowUp" });
      await vi.waitFor(() => expect(box()).toHaveFocus());
      expect(box()).toHaveValue("line one");

      await up();
      await vi.waitFor(() => expect(box()).toHaveValue("older"));
      expect(details()).toHaveValue("");
      await down();
      await vi.waitFor(() => expect(details()).toHaveValue("line two\nline three"));
      expect(box()).toHaveValue("line one");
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
