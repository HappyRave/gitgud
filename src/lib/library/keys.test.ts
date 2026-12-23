import { describe, expect, it } from "vitest";
import { libraryKey, type LibraryKeyState } from "./keys";

const rows = [
  { id: "a", path: "C:/a", missing: false },
  { id: "b", path: "C:/b", missing: true },
  { id: "c", path: "C:/c", missing: false },
];

function press(key: string, state: Partial<LibraryKeyState> = {}, init: KeyboardEventInit = {}, target: EventTarget = document.body) {
  const event = new KeyboardEvent("keydown", { key, ...init });
  Object.defineProperty(event, "target", { value: target });
  return libraryKey(event, { rows, selectedId: "a", filterInput: null, query: "", ...state });
}

describe("libraryKey", () => {
  it("undoes and redoes Library changes", () => {
    expect(press("z", {}, { ctrlKey: true })).toEqual({ kind: "undo" });
    expect(press("y", {}, { ctrlKey: true })).toEqual({ kind: "redo" });
  });

  it("moves the selection within the rows, starting at the top when none is selected", () => {
    expect(press("ArrowDown")).toEqual({ kind: "select", id: "b" });
    expect(press("ArrowDown", { selectedId: "c" })).toEqual({ kind: "select", id: "c" });
    expect(press("ArrowUp", { selectedId: "a" })).toEqual({ kind: "select", id: "a" });
    expect(press("ArrowDown", { selectedId: null })).toEqual({ kind: "select", id: "b" });
    expect(press("ArrowUp", { selectedId: null })).toEqual({ kind: "select", id: "a" });
    expect(press("ArrowDown", { rows: [] })).toBeNull();
  });

  it("opens the selected repo, not a missing one", () => {
    expect(press("Enter")).toEqual({ kind: "open", path: "C:/a" });
    expect(press("Enter", { selectedId: "b" })).toBeNull();
    expect(press("Enter", { selectedId: null })).toBeNull();
  });

  it("Enter on a focused row opens the selected one, and leaves a button to itself", () => {
    const row = document.createElement("div");
    row.className = "lr";
    expect(press("Enter", { selectedId: "c" }, {}, row)).toEqual({ kind: "open", path: "C:/c" });
    expect(press("Enter", { selectedId: "c" }, {}, document.createElement("button"))).toBeNull();
  });

  it("removes with Del and clears a filter with Esc", () => {
    expect(press("Delete")).toEqual({ kind: "remove", id: "a" });
    expect(press("Escape", { query: "boat" })).toEqual({ kind: "clearQuery" });
    expect(press("Escape")).toBeNull();
  });

  it("sends typing to the filter, and leaves other text fields alone", () => {
    expect(press("b")).toEqual({ kind: "focusFilter" });
    expect(press(" ")).toBeNull();
    expect(press("b", {}, { ctrlKey: true })).toBeNull();

    const other = document.createElement("input");
    expect(press("ArrowDown", {}, {}, other)).toBeNull();

    const filter = document.createElement("input");
    expect(press("b", { filterInput: filter }, {}, filter)).toBeNull();
    expect(press("Delete", { filterInput: filter }, {}, filter)).toBeNull();
    expect(press("Enter", { filterInput: filter }, {}, filter)).toEqual({ kind: "open", path: "C:/a" });
  });
});
