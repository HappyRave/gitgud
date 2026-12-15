import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import ContextMenu, { grouped } from "./ContextMenu.svelte";

describe("grouped", () => {
  const item = (label: string) => ({ label, run: () => {} });

  it("marks where each group after the first begins, skipping empty ones", () => {
    const items = grouped([], [item("a"), item("b")], [], [item("c")]);
    expect(items.map((i) => [i.label, !!i.group])).toEqual([
      ["a", false],
      ["b", false],
      ["c", true],
    ]);
  });
});

describe("ContextMenu", () => {
  it("ticks what's on, draws a line between groups, and runs an entry once closed", async () => {
    const calls: string[] = [];
    const entry = (label: string, checked: boolean) => ({ label, checked, run: () => calls.push(label) });
    render(ContextMenu, { x: 10, y: 10, items: grouped([entry("Red", true), entry("Green", false)], [entry("Sharp", false)]), onclose: () => calls.push("closed") });

    expect(screen.getByRole("menuitemcheckbox", { name: "Red" })).toBeChecked();
    expect(screen.getByRole("menuitemcheckbox", { name: "Green" })).not.toBeChecked();
    expect(screen.getAllByRole("separator")).toHaveLength(1);
    await fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Green" }));
    expect(calls).toEqual(["closed", "Green"]);
  });

  it("shows two entries with the same text", () => {
    const entry = { label: "Level.unity", run: () => {} };
    render(ContextMenu, { x: 10, y: 10, items: [entry, { ...entry }], onclose: () => {} });

    expect(screen.getAllByRole("menuitem", { name: "Level.unity" })).toHaveLength(2);
  });

  it("jumps with Home, End and an entry's first letter", async () => {
    const entry = (label: string) => ({ label, run: () => {} });
    render(ContextMenu, { x: 10, y: 10, items: [entry("Rename…"), entry("Compare"), entry("Rebase…"), entry("Delete")], onclose: () => {} });
    const focused = () => document.activeElement?.textContent?.trim();

    for (const [key, at] of [["End", "Delete"], ["Home", "Rename…"], ["r", "Rebase…"], ["r", "Rename…"], ["z", "Rename…"]]) {
      await fireEvent.keyDown(window, { key });
      expect(focused()).toBe(at);
    }
  });

  it("gives the focus back when it closes, unless something took it", () => {
    const row = document.body.appendChild(document.createElement("button"));
    const other = document.body.appendChild(document.createElement("input"));
    const open = () => render(ContextMenu, { x: 10, y: 10, items: [{ label: "Copy", run: () => {} }], onclose: () => {} });
    row.focus();

    open().unmount();
    expect(row).toHaveFocus();
    const menu = open();
    other.focus();
    menu.unmount();
    expect(other).toHaveFocus();
    row.remove();
    other.remove();
  });

  it("clamps coordinates within the viewport and handles keyboard navigation", async () => {
    const originalRect = HTMLElement.prototype.getBoundingClientRect;
    HTMLElement.prototype.getBoundingClientRect = () =>
      ({ width: 220, height: 120, top: 0, left: 0, bottom: 120, right: 220, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
    try {
      const runFirst = vi.fn();
      const runSecond = vi.fn();
      const onclose = vi.fn();

      render(ContextMenu, {
        x: window.innerWidth - 10,
        y: window.innerHeight - 10,
        items: [
          { label: "First", run: runFirst },
          { label: "Second", hint: "F2", run: runSecond },
        ],
        onclose,
      });

      const menu = screen.getByRole("menu");
      await vi.waitFor(() => {
        expect(parseInt(menu.style.left, 10)).toBeLessThanOrEqual(window.innerWidth - 224);
        expect(parseInt(menu.style.top, 10)).toBeLessThanOrEqual(window.innerHeight - 124);
      });

      await fireEvent.keyDown(window, { key: "ArrowDown" });
      expect(document.activeElement).toBe(screen.getByRole("menuitem", { name: /Second/ }));

      await fireEvent.keyDown(window, { key: "Escape" });
      expect(onclose).toHaveBeenCalled();
    } finally {
      HTMLElement.prototype.getBoundingClientRect = originalRect;
    }
  });
});
