import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { Composition, DiskSpace } from "$lib/api";
import type { RepoComposition } from "$lib/composition/composition.svelte";
import { DiskReadings } from "$lib/composition/disk.svelte";
import { mockCommands } from "$lib/test/ipc";
import CompositionCard from "./CompositionCard.svelte";

const MB = 1024 * 1024;
const share = (name: string, bytes: number, files = 1) => ({ name, bytes, files });

const BOAT: Composition = {
  code: [share("C#", 3 * MB, 400), share("ShaderLab", 1 * MB, 12)],
  kinds: [share("Textures", 900 * MB, 1000), share("Other", 60 * MB, 5000), share("Code", 4 * MB, 412)],
  lfsFiles: 900,
  missing: 0,
};

function card(value: Composition | null, error: string | null = null) {
  const retry = vi.fn();
  const composition = { value, error, retry, disk: new DiskReadings() } as unknown as RepoComposition;
  const view = render(CompositionCard, { name: "boat", repoId: 1, composition });
  return { ...view, composition, retry };
}
const rows = () => within(screen.getByRole("list")).getAllByRole("listitem").map((li) => li.textContent?.replace(/\s+/g, " ").trim());

describe("CompositionCard", () => {
  it("opens on code by share, and switches to every file by weight", async () => {
    card(BOAT);
    expect(rows()).toEqual(["C# 3.0 MB 75.0 %", "ShaderLab 1.0 MB 25.0 %"]);
    expect(screen.getByText(/^412 files · excludes docs/)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("radio", { name: "Files" }));
    expect(rows()).toEqual(["Textures 900 MB 93.4 %", "Code 4.0 MB 0.4 %", "Other 60 MB 6.2 %"]);
    expect(screen.getByText("6,412 files · LFS files at their real size")).toBeInTheDocument();
  });

  it("counts the languages Other stands for", () => {
    const code = ["Python", "C++", "Go", "Lua", "Ruby", "Perl"].map((n, i) => share(n, 100 - i));
    card({ ...BOAT, code });
    expect(rows().at(-1)).toMatch(/^Other/);
    expect(screen.getByText(/6 files · 6 languages ·/)).toBeInTheDocument();
  });

  it("shows files alone when there is no code", () => {
    card({ code: [], kinds: [share("Audio", 5 * MB, 3)], lfsFiles: 0, missing: 0 });
    expect(screen.queryByRole("radiogroup")).not.toBeInTheDocument();
    expect(rows()).toEqual(["Audio 5.0 MB 100.0 %"]);
    expect(screen.getByText("3 files · no LFS files · no code found")).toBeInTheDocument();
  });

  it("tells a repo being read, an empty one and a partial clone apart", async () => {
    const { rerender, composition } = card(null);
    expect(screen.getByRole("progressbar", { name: "Reading files…" })).toBeInTheDocument();
    const show = (value: Composition) => rerender({ composition: { ...composition, value, disk: composition.disk } as unknown as RepoComposition });

    await show({ code: [], kinds: [], lfsFiles: 0, missing: 0 });
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(screen.getByText("Nothing committed yet.")).toBeInTheDocument();

    await show({ code: [], kinds: [], lfsFiles: 0, missing: 12 });
    expect(screen.queryByText("Nothing committed yet.")).not.toBeInTheDocument();
    expect(screen.getByText(/^12 files not downloaded, excluded/)).toBeInTheDocument();
  });

  it("says why the files can't be read, and tries again", async () => {
    const { retry } = card(null, "bad object");
    expect(screen.getByRole("alert")).toHaveTextContent("Couldn't read the files: bad object");
    await fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(retry).toHaveBeenCalledOnce();
  });
});

describe("CompositionCard, on this disk", () => {
  const SPACE: DiskSpace = {
    ignored: [
      { path: "Library", bytes: 500 * MB },
      { path: "Temp", bytes: 40 * MB },
      { path: "Logs", bytes: 30 * MB },
      { path: "obj", bytes: 20 * MB },
      { path: "Build", bytes: 6 * MB },
      { path: "UserSettings", bytes: 4 * MB },
    ],
    looseBytes: 0,
    gitBytes: 100 * MB,
    unread: 1,
  };

  it("measures only when asked, then lists the biggest ignored folders and git's data", async () => {
    const calls = mockCommands({ repo_disk_space: () => SPACE });
    card(BOAT);
    const disk = within(screen.getByRole("region", { name: "On this disk" }));
    expect(disk.getByText(/Large folders may take time/)).toBeInTheDocument();
    expect(calls).toHaveLength(0);

    await fireEvent.click(disk.getByRole("button", { name: "Measure" }));
    expect(await disk.findByText("Library/")).toBeInTheDocument();
    expect(calls.map((c) => c.args)).toEqual([{ id: 1 }]);
    expect(disk.getAllByRole("term").map((t) => t.textContent)).toEqual(["Library/", "Temp/", "Logs/", "obj/", "2 more folders", "Git's own data"]);
    expect(disk.getAllByRole("definition").map((d) => d.textContent)).toEqual(["500 MB", "40 MB", "30 MB", "20 MB", "10 MB", "100 MB"]);
    expect(disk.getByText("700 MB")).toBeInTheDocument();
    expect(disk.getByText(/^1 folder couldn't be read/)).toBeInTheDocument();
  });

  it("offers another try when it fails", async () => {
    let fails = true;
    mockCommands({
      repo_disk_space: () => {
        if (fails) {
          throw "git is gone";
        }
        return SPACE;
      },
    });
    card(BOAT);
    await fireEvent.click(screen.getByRole("button", { name: "Measure" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't measure: git is gone");
    fails = false;
    await fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Library/")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("leaves a result with the repo it was measured for", async () => {
    let answer = (_: DiskSpace) => {};
    mockCommands({ repo_disk_space: () => new Promise((done) => (answer = done)) });
    const { rerender } = card(BOAT);
    await fireEvent.click(screen.getByRole("button", { name: "Measure" }));
    expect(screen.getByRole("progressbar", { name: "Measuring…" })).toBeInTheDocument();

    await rerender({ repoId: 2, name: "other" });
    answer(SPACE);
    await new Promise((r) => setTimeout(r));
    expect(screen.queryByText("Library/")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Measure" })).toBeInTheDocument();

    await rerender({ repoId: 1, name: "boat" });
    expect(screen.getByText("Library/")).toBeInTheDocument();
  });
});
