import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { FoundRepos } from "$lib/api";
import { Failure } from "$lib/failure";
import { mockCommands } from "$lib/test/ipc";
import EmptyLibrary from "./EmptyLibrary.svelte";

const FOUND: FoundRepos = {
  places: ["Documents\\Projects", "source\\repos", "Sourcetree"],
  repos: [
    { name: "boat", path: "C:\\Users\\max\\Documents\\Projects\\boat", shown: "Documents\\Projects\\boat" },
    { name: "playfield", path: "D:\\Work\\playfield", shown: "D:\\Work\\playfield" },
  ],
};

function setup(found: () => FoundRepos, props = {}) {
  const calls = mockCommands({ library_find_repos: found });
  const on = { onadd: vi.fn(), onopen: vi.fn(), onscan: vi.fn(), onclone: vi.fn(), onerror: vi.fn() };
  const view = render(EmptyLibrary, { ...on, ...props });
  return { calls, on, view };
}

describe("EmptyLibrary", () => {
  it("offers the repositories found on this PC and adds the ticked ones", async () => {
    const { on } = setup(() => FOUND);
    expect(screen.getByText("Looking for the ones already on this PC…")).toBeInTheDocument();
    expect(await screen.findByText("Found 2 repositories on this PC")).toBeInTheDocument();
    expect(screen.getByText("In Documents\\Projects, source\\repos and Sourcetree. Nothing is moved or changed.")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("checkbox", { name: /boat/ }));
    await fireEvent.click(screen.getByRole("button", { name: "Add 1 repository" }));
    expect(on.onadd).toHaveBeenCalledWith([{ path: "D:\\Work\\playfield", folderPath: null, name: "playfield" }]);

    await fireEvent.click(screen.getByRole("button", { name: "Tick all" }));
    expect(screen.getByRole("button", { name: "Add 2 repositories" })).toBeEnabled();
    await fireEvent.click(screen.getByRole("button", { name: "Untick all" }));
    expect(screen.getByRole("button", { name: "Add 0 repositories" })).toBeDisabled();
  });

  it("says how to begin when none are found, or the search fails", async () => {
    const { on } = setup(() => {
      throw "disk gone";
    });
    expect(await screen.findByText("Add one you have, scan a folder for them, or clone one.")).toBeInTheDocument();
    expect(on.onerror).toHaveBeenCalledWith(new Failure("disk gone"));
    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));
    await fireEvent.click(screen.getByRole("button", { name: "Scan a folder…" }));
    await fireEvent.click(screen.getByRole("button", { name: "Clone…" }));
    expect([on.onopen, on.onscan, on.onclone].map((f) => f.mock.calls.length)).toEqual([1, 1, 1]);
  });

  it("searches once, when the Library is first shown", async () => {
    const { calls, view } = setup(() => FOUND, { active: false });
    expect(calls).toHaveLength(0);
    await view.rerender({ active: true });
    await screen.findByText("Found 2 repositories on this PC");
    await view.rerender({ active: false });
    await view.rerender({ active: true });
    expect(calls).toHaveLength(1);
  });

  it("offers nothing to add while the Library can't be read", () => {
    const { calls } = setup(() => FOUND, { unreadable: true });
    expect(calls).toHaveLength(0);
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual(["Open repository…"]);
  });
});
