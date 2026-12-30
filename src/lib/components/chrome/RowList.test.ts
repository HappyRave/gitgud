import { createRawSnippet, tick } from "svelte";
import { expect, it } from "vitest";
import type { Entry } from "$lib/api";
import { revisionList, type Row } from "$lib/changes/rows";
import { parseFilter } from "$lib/changes/filter";
import { mountLive } from "$lib/test/liveProps.svelte";
import RowList from "./RowList.svelte";

const rowsOf = (n: number): Row[] =>
  revisionList(
    Array.from({ length: n }, (_, i): Entry => ({ path: `f${String(i).padStart(4, "0")}.txt`, kind: "tracked", index: "modified", worktree: null })),
    { view: "list", query: parseFilter(""), exts: new Set(), stats: new Map(), folds: new Map() },
  ).rows;

const row = createRawSnippet<[Row]>((r) => {
  const it = r();
  return { render: () => `<li class="r">${it.kind === "file" ? it.name : ""}</li>` };
});

it("keeps the rows scrolled to when the list is read again, and forgets them once it got shorter", async () => {
  const view = mountLive(RowList, { rows: rowsOf(600), label: "Files", current: "f0500.txt" as string | null, row });
  await tick();
  const drawn = () => document.querySelectorAll(".r").length;
  const has = (name: string) => [...document.querySelectorAll(".r")].some((r) => r.textContent === name);
  expect([drawn(), has("f0500.txt")]).toEqual([360, true]);

  view.props.current = "f0001.txt";
  view.props.rows = rowsOf(600);
  await tick();
  expect([drawn(), has("f0500.txt")]).toEqual([360, true]);

  view.props.rows = rowsOf(200);
  await tick();
  view.props.rows = rowsOf(600);
  await tick();
  expect([drawn(), has("f0500.txt")]).toEqual([240, false]);
  view.destroy();
});
