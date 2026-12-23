import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import FindBar, { type FindHits } from "./FindBar.svelte";

function setup(rows: number[] = [3, 9, 40], files: number[] = []) {
  const calls = mockCommands({ graph_find: ({ inFiles }) => (inFiles ? files : rows) });
  const onreveal = vi.fn();
  const onclose = vi.fn();
  let hits: FindHits | null = null;
  const view = render(FindBar, {
    props: {
      repoId: 2,
      graphVersion: 0,
      onreveal,
      onclose,
      get hits() {
        return hits;
      },
      set hits(h: FindHits | null) {
        hits = h;
      },
    },
  });
  return { calls, onreveal, onclose, view, hits: () => hits };
}

const field = () => screen.getByRole("textbox", { name: "Find commits" });
const count = () => document.querySelector<HTMLElement>(".count")!;
const countSays = (text: string) => vi.waitFor(() => expect(count().textContent).toBe(text));

describe("FindBar", () => {
  it("focuses itself, searches messages and changed files after a pause, and reveals the first match", async () => {
    const { calls, onreveal } = setup();
    expect(field()).toHaveFocus();
    expect(count().style.getPropertyValue("--cw")).toBe("0ch");

    await fireEvent.input(field(), { target: { value: "blimp" } });

    await vi.waitFor(() => expect(onreveal).toHaveBeenCalledWith(3));
    expect(calls).toEqual([
      { cmd: "graph_find", args: { id: 2, query: "blimp" } },
      { cmd: "graph_find", args: { id: 2, query: "blimp", inFiles: true } },
    ]);
    await countSays("1 of 3");
  });

  it("sizes the count for the total, so stepping keeps its width", async () => {
    setup(Array.from({ length: 12 }, (_, i) => i));
    await fireEvent.input(field(), { target: { value: "x" } });
    await countSays("1 of 12");
    const width = count().style.getPropertyValue("--cw");

    await fireEvent.keyDown(field(), { key: "Enter", shiftKey: true });

    await countSays("12 of 12");
    expect(count().style.getPropertyValue("--cw")).toBe(width);
    expect(width).toBe("8ch");
  });

  it("renders previous/next match buttons inside .navs alongside close", async () => {
    setup();
    await fireEvent.input(field(), { target: { value: "x" } });
    await countSays("1 of 3");
    const navs = document.querySelector<HTMLElement>(".navs")!;
    expect(navs).toBeInTheDocument();
    expect(navs.querySelectorAll("button")).toHaveLength(2);
    expect(screen.getByRole("button", { name: "Previous match" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Next match" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Close find" })).toBeInTheDocument();
  });

  it("merges file hits in order, marks file-only rows, and keeps the current match", async () => {
    const { onreveal, hits } = setup([9], [3, 9]);
    await fireEvent.input(field(), { target: { value: "settings" } });

    await countSays("2 of 2");
    expect(onreveal.mock.calls).toEqual([[9]]);
    expect([...hits()!.rows]).toEqual([
      [3, "file"],
      [9, "text"],
    ]);
    expect(hits()!.current).toBe(9);
    expect(hits()!.query).toBe("settings");
  });

  it("reveals the first file hit when no message matches", async () => {
    const { onreveal } = setup([], [7]);
    await fireEvent.input(field(), { target: { value: "systemsta" } });

    await vi.waitFor(() => expect(onreveal).toHaveBeenCalledWith(7));
    await countSays("1 of 1");
  });

  it("searches again on a rebuilt graph without revealing anything", async () => {
    const { onreveal, view, calls } = setup();
    await fireEvent.input(field(), { target: { value: "x" } });
    await countSays("1 of 3");

    await view.rerender({ graphVersion: 1 });

    await countSays("3 found");
    expect(calls.filter((c) => c.cmd === "graph_find" && !(c.args as { inFiles?: boolean }).inFiles)).toHaveLength(2);
    expect(onreveal).toHaveBeenCalledTimes(1);
  });

  it("Enter and Shift+Enter walk the matches, wrapping around", async () => {
    const { onreveal } = setup();
    await fireEvent.input(field(), { target: { value: "x" } });
    await countSays("1 of 3");

    await fireEvent.keyDown(field(), { key: "Enter" });
    await fireEvent.keyDown(field(), { key: "Enter", shiftKey: true });
    await fireEvent.keyDown(field(), { key: "Enter", shiftKey: true });

    expect(onreveal.mock.calls.map(([r]) => r)).toEqual([3, 9, 3, 40]);
    await countSays("3 of 3");
  });

  it("keeps Esc from the views around it", async () => {
    const { onclose } = setup();
    const around = vi.fn();
    window.addEventListener("keydown", around);
    await fireEvent.keyDown(field(), { key: "Escape" });
    window.removeEventListener("keydown", around);
    expect(onclose).toHaveBeenCalled();
    expect(around).not.toHaveBeenCalled();
  });

  it("says when nothing matches; Esc closes", async () => {
    const { onclose, onreveal } = setup([]);
    await fireEvent.input(field(), { target: { value: "zzz" } });

    await countSays("no match");
    await fireEvent.keyDown(field(), { key: "Escape" });
    expect(onclose).toHaveBeenCalled();
    expect(onreveal).not.toHaveBeenCalled();
  });
});
