import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Job, JobDetail } from "$lib/api";
import JobsDrawer from "$lib/components/jobs/JobsDrawer.svelte";
import { jobCenter } from "$lib/jobs/center.svelte";
import { mockCommands } from "$lib/test/ipc";

function job(over: Partial<Job> & Pick<Job, "id" | "title">): Job {
  return {
    repo: 1,
    root: "C:/work/game",
    kind: "pull",
    background: false,
    cancellable: true,
    state: "running",
    waiting: null,
    steps: [
      { name: "Fetch", state: "done", ms: 4100 },
      { name: "LFS files", state: "running", ms: null },
      { name: "Update files", state: "pending", ms: null },
    ],
    progress: null,
    error: null,
    queuedAt: 0,
    startedAt: Date.now() - 42_000,
    endedAt: null,
    ...over,
  };
}

const PULL = job({ id: 1, title: "Pull origin/main" });
const DETAIL: JobDetail = {
  job: PULL,
  files: [
    { path: "Assets/Art/hero.psd", done: 50, total: 100 },
    { path: "Assets/Art/sky.png", done: 10, total: 10 },
  ],
  log: [
    { at: 0, kind: "command", text: "git lfs fetch origin main" },
    { at: 1, kind: "out", text: "downloaded 1/2  10 B  Assets/Art/sky.png" },
  ],
  logDropped: 0,
};

describe("JobsDrawer", () => {
  afterEach(async () => {
    for (const j of jobCenter.live) {
      jobCenter.upsert({ ...j, state: "done", endedAt: 1 });
    }
    await jobCenter.dismiss();
    jobCenter.toggle(false);
  });

  it("lists jobs and shows the selected one's log, steps and files", async () => {
    const calls = mockCommands({ job_detail: () => DETAIL, jobs_dismiss: () => null });
    jobCenter.upsert(PULL);
    jobCenter.upsert(job({ id: 2, repo: 2, root: "C:/work/site", title: "Push main", state: "queued", waiting: "after Fetch" }));
    jobCenter.show(1);
    render(JobsDrawer);

    const drawer = screen.getByRole("region", { name: "Jobs" });
    expect(within(drawer).getByText("2 live")).toBeInTheDocument();
    const queued = within(drawer).getByRole("button", { name: /site Push main/ });
    expect(queued).toHaveTextContent("after Fetch");
    // Waiting, not working: dotted, never the sweep.
    expect(queued.querySelector(".bar")).toHaveClass("job-queued");
    expect(queued.querySelector(".bar")).not.toHaveClass("job-sweep");
    expect(within(drawer).getByRole("button", { name: /game Pull origin\/main/ }).querySelector(".bar")).toHaveClass("job-sweep");

    expect(await within(drawer).findByText(/\$ git lfs fetch origin main/)).toBeInTheDocument();
    await fireEvent.click(within(drawer).getByRole("tab", { name: "Steps" }));
    expect(within(drawer).getByText("4.1 s")).toBeInTheDocument();
    await fireEvent.click(within(drawer).getByRole("tab", { name: "Files 2" }));
    expect(within(drawer).getByText("Assets/Art/hero.psd")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "job_detail")[0].args).toEqual({ id: 1 });
  });

  it("re-reads a running job's detail, cancels it, and dismisses it once ended", async () => {
    vi.useFakeTimers();
    try {
      const calls = mockCommands({ job_detail: () => DETAIL, cancel_job: () => true, jobs_dismiss: () => null });
      jobCenter.upsert(PULL);
      jobCenter.show(1);
      render(JobsDrawer);
      await vi.advanceTimersByTimeAsync(1100);
      expect(calls.filter((c) => c.cmd === "job_detail").length).toBeGreaterThanOrEqual(3);

      await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
      expect(calls.find((c) => c.cmd === "cancel_job")?.args).toEqual({ id: 1 });

      jobCenter.upsert({ ...PULL, state: "cancelled", endedAt: Date.now() });
      await vi.advanceTimersByTimeAsync(0);
      await fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
      expect(calls.find((c) => c.cmd === "jobs_dismiss")?.args).toEqual({ ids: [1] });
      expect(jobCenter.get(1)).toBeUndefined();
    } finally {
      vi.useRealTimers();
    }
  });

  it("says why a job couldn't be cancelled", async () => {
    mockCommands({ job_detail: () => DETAIL, cancel_job: () => Promise.reject("no such job"), jobs_dismiss: () => null });
    jobCenter.upsert(PULL);
    jobCenter.show(1);
    render(JobsDrawer);
    await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(await screen.findByText("Can't cancel: no such job")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeEnabled();
  });

  it("never shows the last job's log under the selected one, and says when a log can't be read", async () => {
    let fail!: () => void;
    mockCommands({
      job_detail: ({ id }) => (id === 1 ? DETAIL : new Promise((_, reject) => (fail = () => reject(new Error("log gone"))))),
      jobs_dismiss: () => null,
    });
    jobCenter.upsert(PULL);
    jobCenter.upsert(job({ id: 2, title: "Push main", state: "done", endedAt: Date.now() }));
    jobCenter.show(1);
    render(JobsDrawer);
    await screen.findByText(/git lfs fetch origin main/);

    jobCenter.show(2);
    expect(await screen.findByText("Loading…")).toBeInTheDocument();
    expect(screen.queryByText(/git lfs fetch origin main/)).toBeNull();
    fail();
    expect(await screen.findByRole("alert")).toHaveTextContent("log gone");
  });

  it("says whether the log was copied", async () => {
    const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error("clipboard busy"));
    vi.stubGlobal("navigator", { clipboard: { writeText } });
    try {
      mockCommands({ job_detail: () => DETAIL, jobs_dismiss: () => null });
      jobCenter.upsert(PULL);
      jobCenter.show(1);
      render(JobsDrawer);
      await fireEvent.click(await screen.findByRole("button", { name: "Copy log" }));
      expect(await screen.findByRole("button", { name: "Copied" })).toBeInTheDocument();
      expect(writeText.mock.calls[0][0]).toContain("$ git lfs fetch origin main\n");
      await fireEvent.click(screen.getByRole("button", { name: "Copied" }));
      expect(await screen.findByRole("alert")).toHaveTextContent("clipboard busy");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("closes on Escape", async () => {
    mockCommands({ job_detail: () => null, jobs_dismiss: () => null });
    jobCenter.toggle(true);
    render(JobsDrawer);
    await fireEvent.keyDown(screen.getByRole("region", { name: "Jobs" }), { key: "Escape" });
    expect(jobCenter.open).toBe(false);
  });
});
