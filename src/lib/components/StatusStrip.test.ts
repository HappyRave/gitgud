import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { GitInfo, Progress } from "$lib/api";
import { cloneTask } from "$lib/clone.svelte";
import StatusStrip from "$lib/components/StatusStrip.svelte";
import { mockCommands } from "$lib/test/ipc";

const MB = 1024 ** 2;

function strip(progress: Progress | null) {
  return render(StatusStrip, {
    repoId: 1,
    root: "C:/work/repo",
    fetching: { op: "pull", progress },
    busy: false,
    working: "",
    notice: null,
    upstreamLine: null,
    radar: null,
    active: false,
    git: new Promise<GitInfo>(() => {}),
  });
}

describe("StatusStrip task", () => {
  it("sweeps the bar under a step that has nothing to count", () => {
    strip({ phase: "Saving undo snapshot", percent: 0, done: 0, total: 0, bytes: null });
    expect(screen.getByLabelText("Pull progress")).toHaveTextContent("Pulling · Saving undo snapshot…");
    expect(screen.getByRole("progressbar")).not.toHaveAttribute("aria-valuenow");
  });

  it("fills the bar by bytes while LFS files download, with the time left", () => {
    strip({
      phase: "Downloading LFS files",
      percent: 40,
      done: 3,
      total: 10,
      bytes: { done: 360 * MB, total: 900 * MB, perSec: 20 * MB, etaSecs: 27 },
    });
    expect(screen.getByLabelText("Pull progress")).toHaveTextContent(
      "Pulling · Downloading LFS files · 360 MB / 900 MB · 3 / 10 files · 20 MB/s · 27 s left",
    );
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");
  });

  it("hides Cancel when uncancellable and shows Cancelling… after clicking Cancel", async () => {
    mockCommands({ cancel_task: () => new Promise(() => {}) });
    const view = render(StatusStrip, {
      repoId: 1,
      root: "C:/work/repo",
      fetching: {
        op: "pull",
        progress: { phase: "Saving undo snapshot", percent: 0, done: 0, total: 0, bytes: null, cancellable: false },
      },
      busy: false,
      working: "",
      writeWorking: "Committing…",
      notice: null,
      upstreamLine: null,
      radar: null,
      active: false,
      git: new Promise<GitInfo>(() => {}),
    });
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
    expect(screen.getByText(/Committing…/)).toBeInTheDocument();

    await view.rerender({
      repoId: 1,
      root: "C:/work/repo",
      fetching: { op: "fetch", progress: { phase: "Receiving objects", percent: 10, done: 1, total: 10, bytes: null, cancellable: true } },
      busy: false,
      working: "",
      notice: null,
      upstreamLine: null,
      radar: null,
      active: false,
      git: new Promise<GitInfo>(() => {}),
    });
    const cancel = screen.getByRole("button", { name: "Cancel" });
    await fireEvent.click(cancel);
    expect(screen.getByRole("button", { name: "Cancelling…" })).toBeDisabled();
  });

  it("shows running clone progress across tabs with Show and Cancel", async () => {
    let finish!: (p: string) => void;
    mockCommands({
      clone_repo: () => new Promise<string>((r) => (finish = r)),
      cancel_clone: () => true,
    });
    const cloning = cloneTask.run({
      url: "https://example.invalid/repo.git",
      dest: "C:/work/my-game",
      folderPath: null,
      longPaths: false,
      lfsPartial: false,
    });
    render(StatusStrip, {
      repoId: 1,
      root: "C:/work/repo",
      fetching: null,
      busy: false,
      working: "",
      notice: null,
      upstreamLine: null,
      radar: null,
      active: true,
      git: new Promise<GitInfo>(() => {}),
      onshowclone: () => {},
    });
    expect(await screen.findByLabelText("Clone progress")).toHaveTextContent("Cloning my-game");
    expect(screen.getByRole("button", { name: "Show" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
    await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
    finish("C:/work/my-game");
    await cloning;
  });
});
