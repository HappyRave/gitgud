import { fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GitInfo, Job } from "$lib/api";
import StatusStrip from "$lib/components/chrome/StatusStrip.svelte";
import { jobCenter } from "$lib/jobs/center.svelte";
import { HIDE_AFTER_MS, SHOW_AFTER_MS } from "$lib/jobs/shown.svelte";
import { endLiveJobs, job as baseJob } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";

const MB = 1024 ** 2;

const job = (over: Partial<Job>) => baseJob({ id: 1, kind: "pull", title: "Pull origin/main", ...over });

function strip(notice: string | null = null, active = true) {
  return render(StatusStrip, {
    repoId: 1,
    root: "C:/work/repo",
    busy: false,
    working: "",
    notice,
    upstreamLine: null,
    radar: null,
    active,
    git: new Promise<GitInfo>(() => {}),
  });
}

describe("StatusStrip jobs", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    mockCommands({
      jobs_dismiss: () => null,
      vitals: () => ({ samples: [], traffic: [] }),
      repo_caches: () => [],
      repo_composition: () => ({ code: [{ name: "Rust", bytes: 10, files: 1 }], kinds: [{ name: "Code", bytes: 10, files: 1 }], lfsFiles: 0, missing: 0 }),
    });
  });
  afterEach(async () => {
    vi.useRealTimers();
    endLiveJobs();
    await jobCenter.dismiss();
    jobCenter.toggle(false);
  });

  it("shows a job once it has lasted a moment, with its line, percent and the others' count", async () => {
    strip("Fetched");
    jobCenter.upsert(
      job({
        progress: {
          phase: "Downloading LFS files",
          percent: 40,
          done: 3,
          total: 10,
          bytes: { done: 360 * MB, total: 900 * MB, perSec: 20 * MB, etaSecs: 27 },
          cancellable: true,
        },
      }),
    );
    jobCenter.upsert(job({ id: 2, repo: 2, title: "Fetch", kind: "fetch" }));
    await vi.advanceTimersByTimeAsync(SHOW_AFTER_MS - 20);
    expect(screen.queryByRole("button", { name: /^Jobs:/ })).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent("Fetched");

    await vi.advanceTimersByTimeAsync(40);
    const ind = screen.getByRole("button", { name: /^Jobs:/ });
    expect(ind).toHaveTextContent(
      "Pull origin/main · Downloading LFS files · 360 MB / 900 MB · 3 / 10 files · 20 MB/s · 27 s left",
    );
    expect(ind).toHaveTextContent("40%");
    expect(ind).toHaveTextContent("+1");
    expect(ind.querySelectorAll(".bar")).toHaveLength(2);
  });

  it("keeps the indicator between back-to-back jobs, then gives the line back", async () => {
    strip("Committed");
    jobCenter.upsert(job({ kind: "write", title: "Commit" }));
    await vi.advanceTimersByTimeAsync(SHOW_AFTER_MS);
    jobCenter.upsert(job({ kind: "write", title: "Commit", state: "done", endedAt: 1 }));
    await vi.advanceTimersByTimeAsync(HIDE_AFTER_MS / 2);
    jobCenter.upsert(job({ id: 3, kind: "write", title: "Stage" }));
    await vi.advanceTimersByTimeAsync(HIDE_AFTER_MS);
    expect(screen.getByRole("button", { name: /^Jobs:/ })).toHaveTextContent("Stage");

    jobCenter.upsert(job({ id: 3, kind: "write", title: "Stage", state: "done", endedAt: 2 }));
    await vi.advanceTimersByTimeAsync(HIDE_AFTER_MS);
    expect(screen.queryByRole("button", { name: /^Jobs:/ })).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent("Committed");
  });

  it("offers a Jobs button while nothing runs, in the indicator's place", async () => {
    strip("Fetched");
    await fireEvent.click(screen.getByRole("button", { name: "Jobs" }));
    expect(jobCenter.open).toBe(true);
    expect(screen.getByRole("status")).toHaveTextContent("Fetched");

    jobCenter.upsert(job({ id: 7, title: "Fetch" }));
    await vi.advanceTimersByTimeAsync(SHOW_AFTER_MS);
    expect(screen.queryByRole("button", { name: "Jobs" })).toBeNull();
    expect(screen.getByRole("button", { name: /^Jobs:/ })).toBeInTheDocument();
  });

  it("keeps a failure of yours with a red mark until dismissed, and opens the drawer on click", async () => {
    const view = strip();
    jobCenter.upsert(job({ state: "failed", endedAt: 1, title: "Push main", error: "rejected\nhint: pull" }));
    await vi.advanceTimersByTimeAsync(SHOW_AFTER_MS);
    const ind = screen.getByRole("button", { name: /^Jobs:/ });
    // The banner has the reason; here it waits in the tooltip.
    expect(ind).toHaveTextContent(/^Push main failed Show$/);
    expect(ind).toHaveAttribute("title", "Push main failed · rejected · Jobs (Ctrl+J)");
    expect(ind.querySelector(".bar")).toBeNull();
    // A pinned failure hides neither what just happened nor the upstream line.
    await view.rerender({ notice: "Deleted old · Ctrl+Z undoes it" });
    expect(screen.getByRole("status")).toHaveTextContent("Deleted old · Ctrl+Z undoes it");
    await view.rerender({ notice: null, upstreamLine: { state: "Up to date", upstream: " with origin/main", fetched: " · fetched 2 min ago" } });
    expect(screen.getByTitle("Up to date with origin/main · fetched 2 min ago")).toBeInTheDocument();
    await fireEvent.click(ind);
    expect(jobCenter.open).toBe(true);
  });

  it("shows the open repo's languages with the stats", async () => {
    strip();
    await vi.advanceTimersByTimeAsync(2000);
    expect(screen.getByRole("button", { name: "Rust 100%" })).toBeInTheDocument();
  });

  it("hides the job indicator while the tab is inactive", async () => {
    strip(null, false);
    jobCenter.upsert(job({ kind: "fetch", title: "Fetch" }));
    await vi.advanceTimersByTimeAsync(SHOW_AFTER_MS);
    expect(screen.queryByRole("button", { name: /^Jobs:/ })).toBeNull();
  });
});
