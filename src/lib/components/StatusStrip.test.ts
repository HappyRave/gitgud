import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import type { GitInfo, Progress } from "$lib/api";
import StatusStrip from "$lib/components/StatusStrip.svelte";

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
});
