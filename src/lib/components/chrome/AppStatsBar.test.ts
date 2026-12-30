import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { RepoCache, RepoTraffic, VitalsSample } from "$lib/api";
import { jobCenter } from "$lib/jobs/center.svelte";
import { modelCache } from "$lib/model/cache";
import { prefs, setStat, STAT_NAMES } from "$lib/prefs.svelte";
import { endLiveJobs, job } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";
import { vitalsSample } from "$lib/test/vitals";
import { vitalsFeed } from "$lib/vitals/feed.svelte";
import AppStatsBar from "./AppStatsBar.svelte";

const MB = 1024 * 1024;
const BOAT = [{ root: "C:/boat", name: "boat" }];
const cache = (root: string, previewMb: number, unityMb = 0): RepoCache => ({
  root,
  previewBytes: previewMb * MB,
  previewModels: 12,
  previewTextures: 3,
  previewGeometry: 0,
  unityBytes: unityMb * MB,
  metaFiles: 2048,
});
const LOAD = { appBytes: 120 * MB, viewBytes: 280 * MB, gitBytes: 12 * MB };

function backend(
  caches: Record<string, RepoCache>,
  { load = {}, samples, traffic = [] }: { load?: Partial<VitalsSample>; samples?: VitalsSample[]; traffic?: RepoTraffic[] } = {},
) {
  const all = samples ?? [vitalsSample({ ...LOAD, cpu: 64, ...load })];
  return mockCommands({
    vitals: ({ since }) => ({ samples: all.filter((s) => s.at > since), traffic }),
    repo_caches: ({ roots }) => roots.filter((r) => caches[r]).map((r) => caches[r]),
    clear_repo_caches: ({ root }) => {
      caches[root] = cache(root, 0);
      return caches[root];
    },
    repo_composition: () => ({
      code: [
        { name: "C#", bytes: 710, files: 9 },
        { name: "ShaderLab", bytes: 290, files: 3 },
      ],
      kinds: [{ name: "Code", bytes: 1000, files: 12 }],
      lfsFiles: 0,
      missing: 0,
    }),
  });
}

const count = (calls: ReturnType<typeof backend>, cmd: string) => calls.filter((c) => c.cmd === cmd).length;

afterEach(() => {
  vitalsFeed.forget();
  endLiveJobs();
  jobCenter.forget();
});

describe("AppStatsBar", () => {
  it("shows CPU with its level, RAM with the split on hover, and the repo's cache", async () => {
    backend({ "C:/boat": cache("C:/boat", 812, 14) });
    render(AppStatsBar, { repos: BOAT });

    expect(await screen.findByText("64%")).toHaveClass("hot");
    expect(screen.getByRole("button", { name: /RAM 412 MB/ })).toHaveAttribute("title", "app 120 MB · window 280 MB · git 12 MB");
    expect(await screen.findByRole("button", { name: /826 MB/ })).toBeInTheDocument();
  });

  it("shows the speed while something moves, and the day's total for this repo otherwise", async () => {
    const traffic: RepoTraffic[] = [
      { root: "D:/other", today: { down: 900 * MB, up: 0 }, month: { down: 900 * MB, up: 0 }, most: null },
      { root: "c:\\Boat", today: { down: 30 * MB, up: 10 * MB }, month: { down: 50 * MB, up: 10 * MB }, most: null },
    ];
    const samples = [vitalsSample({ at: 2000 })];
    backend({}, { samples, traffic });
    render(AppStatsBar, { repos: BOAT });
    expect(await screen.findByRole("button", { name: "40 MB today" })).toBeInTheDocument();

    samples.push(vitalsSample({ at: 4000, down: 2 * MB, up: 11 * MB }));
    await vitalsFeed.tick();
    expect(await screen.findByRole("button", { name: "11 MB/s" })).toBeInTheDocument();
  });

  it("opens one panel for every stat, on the row of the one clicked, and closes it on a second click", async () => {
    backend({});
    render(AppStatsBar, { repos: BOAT });
    const cpu = await screen.findByRole("button", { name: /CPU/ });
    await fireEvent.click(cpu);
    const pop = screen.getByRole("dialog", { name: "Vitals" });
    expect(within(pop).getByRole("region", { name: "CPU" })).toHaveClass("on");

    await fireEvent.click(screen.getByRole("button", { name: /RAM/ }));
    expect(screen.getByRole("dialog", { name: "Vitals" })).toBe(pop);
    expect(within(pop).getByRole("region", { name: "Memory" })).toHaveClass("on");
    expect(within(pop).getByRole("region", { name: "CPU" })).not.toHaveClass("on");
    expect(cpu).toHaveAttribute("aria-expanded", "false");

    await fireEvent.click(screen.getByRole("button", { name: /RAM/ }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("gives the focus back to the stat when Esc closes a panel holding it", async () => {
    backend({});
    render(AppStatsBar, { repos: BOAT });
    const cpu = await screen.findByRole("button", { name: /CPU/ });
    await fireEvent.click(cpu);
    screen.getByRole("radio", { name: "2 min" }).focus();
    await fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(cpu).toHaveFocus();
  });

  it("clears the repo's caches and the viewers' memory from the panel", async () => {
    const clear = vi.spyOn(modelCache, "clear");
    const calls = backend({ "C:/boat": cache("C:/boat", 812, 14) });
    render(AppStatsBar, { repos: BOAT });

    await fireEvent.click(await screen.findByRole("button", { name: /826 MB/ }));
    const pop = screen.getByRole("dialog", { name: "Vitals" });
    expect(within(pop).getByText("79 % of 1 GB")).toBeInTheDocument();
    expect(within(pop).getByText("812 MB")).toBeInTheDocument();
    expect(within(pop).getByTitle(/2,048 \.meta files/)).toBeInTheDocument();
    expect(within(pop).getByText(/Not touched: LFS objects/)).toBeInTheDocument();

    await fireEvent.click(within(pop).getByRole("button", { name: "Clear 826 MB" }));
    expect(await within(pop).findByText("Freed 826 MB")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "clear_repo_caches").map((c) => c.args)).toEqual([{ root: "C:/boat" }]);
    expect(clear).toHaveBeenCalledOnce();
    expect(within(pop).getByRole("button", { name: "Cleared" })).toBeDisabled();

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    clear.mockRestore();
  });

  it("keeps saying why a clear failed", async () => {
    mockCommands({
      vitals: () => ({ samples: [], traffic: [] }),
      repo_caches: () => [cache("C:/boat", 100)],
      clear_repo_caches: () => {
        throw "a file is in use";
      },
    });
    render(AppStatsBar, { repos: BOAT });
    await fireEvent.click(await screen.findByRole("button", { name: /100 MB/ }));
    await fireEvent.click(screen.getByRole("button", { name: "Clear 100 MB" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("a file is in use");
    expect(screen.queryByText(/Freed/)).not.toBeInTheDocument();
  });

  it("on the Library, totals every repo and clears one without touching the others", async () => {
    const names = ["a", "b", "c", "d", "e", "f", "g"];
    const calls = backend(Object.fromEntries(names.map((n, i) => [`C:/${n}`, cache(`C:/${n}`, (i + 1) * 100)])), {
      load: { cpu: 2 },
      traffic: [
        { root: "C:/b", today: { down: 20 * MB, up: 0 }, month: { down: 700 * MB, up: 0 }, most: null },
        { root: null, today: { down: 30 * MB, up: 0 }, month: { down: 30 * MB, up: 0 }, most: null },
      ],
    });
    render(AppStatsBar, { repos: [...names, "gone"].map((n) => ({ root: `C:/${n}`, name: n })), all: true, repoId: 1 });

    expect(await screen.findByText("2%")).not.toHaveClass("hot");
    expect(screen.getByRole("button", { name: "50 MB today" })).toBeInTheDocument();
    await fireEvent.click(await screen.findByRole("button", { name: "2.7 GB" }));
    const pop = screen.getByRole("dialog");
    expect(within(pop).getByText("Moved today in every repo")).toBeInTheDocument();
    expect(within(pop).getByText("gitgud's updates")).toBeInTheDocument();
    const caches = within(within(pop).getByRole("region", { name: "Caches" }));
    expect(caches.getByText("8 repos · 2.7 GB")).toBeInTheDocument();
    expect(caches.getByText("g")).toBeInTheDocument();
    expect(caches.getByText("2 more")).toBeInTheDocument();
    expect(caches.queryByText("a")).not.toBeInTheDocument();

    await fireEvent.click(caches.getByRole("button", { name: "Clear g" }));
    expect(await caches.findByText("Freed 700 MB")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "clear_repo_caches").map((c) => c.args)).toEqual([{ root: "C:/g" }]);
    expect(caches.getByRole("button", { name: "Clear all 2.1 GB" })).toBeEnabled();
    expect(count(calls, "repo_composition")).toBe(0);
  });

  it.each([true, false])("reads caches when shown and when the panel opens, not on a timer (Library: %s)", async (all) => {
    vi.useFakeTimers();
    const calls = backend({ "C:/boat": cache("C:/boat", 100) });
    render(AppStatsBar, { repos: BOAT, all });
    await vi.advanceTimersByTimeAsync(0);
    expect(count(calls, "repo_caches")).toBe(1);
    await vi.advanceTimersByTimeAsync(5 * 60_000);
    expect(count(calls, "repo_caches")).toBe(1);

    await fireEvent.click(screen.getByRole("button", { name: "100 MB" }));
    expect(count(calls, "repo_caches")).toBe(2);
    await fireEvent.click(screen.getByRole("button", { name: /CPU/ }));
    expect(count(calls, "repo_caches")).toBe(2);
  });

  it("says when the load can't be read, and still offers the caches", async () => {
    mockCommands({
      vitals: () => {
        throw "cannot read processes";
      },
      repo_caches: () => [cache("C:/boat", 0)],
    });
    render(AppStatsBar, { repos: BOAT });
    expect(await screen.findByRole("alert")).toHaveTextContent("CPU / RAM / network unavailable");
    expect(await screen.findByRole("button", { name: /0 B/ })).toBeInTheDocument();
  });

  it("names the repo's top language, and opens what it is made of", async () => {
    vi.useFakeTimers();
    backend({});
    render(AppStatsBar, { repos: BOAT, repoId: 1, head: "1" });
    await vi.advanceTimersByTimeAsync(2000);
    await fireEvent.click(screen.getByRole("button", { name: "C# 71%" }));
    expect(screen.getByRole("dialog", { name: "What boat is made of" })).toHaveTextContent("ShaderLab");
  });
});

describe("choosing stats", () => {
  const rightClick = (el: Element) => fireEvent.contextMenu(el, { clientX: 500, clientY: 500 });

  it("trades a graph for the plain number and back", async () => {
    backend({});
    render(AppStatsBar, { repos: BOAT });
    const cpu = await screen.findByRole("button", { name: /CPU/ });
    expect(cpu.querySelector("svg")).not.toBeNull();
    await rightClick(cpu);
    await fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Graph" }));
    expect(prefs.stats.cpu).toBe("plain");
    expect(cpu.querySelector("svg")).toBeNull();
    expect(cpu).toHaveTextContent("64%");

    await rightClick(cpu);
    const graph = screen.getByRole("menuitemcheckbox", { name: "Graph" });
    expect(graph).toHaveAttribute("aria-checked", "false");
    await fireEvent.click(graph);
    expect(prefs.stats.cpu).toBe("trace");
  });

  it("hides a stat with its panel, and offers no languages on the Library", async () => {
    backend({});
    render(AppStatsBar, { repos: BOAT, all: true });
    const ram = await screen.findByRole("button", { name: /RAM/ });
    await fireEvent.click(ram);
    await rightClick(ram);
    expect(screen.queryByRole("menuitemcheckbox", { name: "Languages" })).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Memory" }));
    expect(prefs.stats.ram).toBe("hidden");
    expect(screen.queryByRole("button", { name: /RAM/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("leaves a way back with everything hidden, and then reads nothing", async () => {
    const calls = backend({});
    STAT_NAMES.forEach((name) => setStat(name, "hidden"));
    render(AppStatsBar, { repos: BOAT, repoId: 1 });
    await fireEvent.click(screen.getByRole("button", { name: "Choose stats" }));
    expect(count(calls, "vitals")).toBe(0);
    await fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "CPU" }));
    expect(await screen.findByText("64%")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Choose stats" })).not.toBeInTheDocument();
  });
});

describe("the Vitals panel", () => {
  async function openPanel(samples: VitalsSample[], traffic: RepoTraffic[] = []) {
    backend({}, { samples, traffic });
    render(AppStatsBar, { repos: BOAT });
    await fireEvent.click(await screen.findByRole("button", { name: /CPU/ }));
    return within(screen.getByRole("dialog", { name: "Vitals" }));
  }

  it("reads back what was used and what ran, from the keyboard", async () => {
    const now = 1_000_000_000;
    jobCenter.upsert(job({ id: 1, title: "Smart Merge", kind: "write", root: "C:/boat", state: "done", startedAt: now - 19_000, endedAt: now - 17_000 }));
    const samples = Array.from({ length: 450 }, (_, i) => vitalsSample({ ...LOAD, at: now - (449 - i) * 2000, cpu: i === 440 ? 90 : 4 }));
    const pop = await openPanel(samples);
    const lane = pop.getByRole("slider", { name: "Read back" });
    const under = () => [...lane.parentElement!.querySelectorAll(".when > span")].map((s) => s.textContent);
    expect(under()).toEqual(["15 min ago", "hover to read back", "now"]);
    expect(pop.getByText("4.0 %")).toBeInTheDocument();

    await fireEvent.keyDown(lane, { key: "ArrowLeft" });
    expect(under()).toEqual(["18 s ago", "Smart Merge"]);
    expect(pop.getByText("90 %")).toBeInTheDocument();

    await fireEvent.keyDown(lane, { key: "End" });
    expect(under()).toEqual(["15 min ago", "hover to read back", "now"]);
  });

  it("follows the pointer over the charts, and lets go when it leaves", async () => {
    const pop = await openPanel(Array.from({ length: 60 }, (_, i) => vitalsSample({ at: 10_000_000 + i * 2000, cpu: i })));
    await fireEvent.click(pop.getByRole("radio", { name: "2 min" }));
    const charts = pop.getByRole("region", { name: "CPU" }).parentElement!;
    charts.getBoundingClientRect = () => ({ left: 0, width: 200 }) as DOMRect;
    await fireEvent(charts, new MouseEvent("pointermove", { clientX: 100, bubbles: true }));
    expect(pop.getByText("1 min ago")).toBeInTheDocument();
    expect(pop.getByText("29 %")).toBeInTheDocument();
    await fireEvent(charts, new MouseEvent("pointerleave"));
    expect(pop.getByText("2 min ago")).toBeInTheDocument();
    expect(pop.getByText("now")).toBeInTheDocument();
  });

  it("draws one line per stretch without a hole", async () => {
    const at = [0, 2000, 60_000, 62_000].map((t) => 10_000_000 + t);
    const pop = await openPanel(at.map((t) => vitalsSample({ at: t })));
    expect(pop.getByRole("region", { name: "CPU" }).querySelectorAll("polyline")).toHaveLength(2);
  });

  it("says what the repo moved today and in 30 days, and what most of it was", async () => {
    const pop = await openPanel(
      [vitalsSample({ at: 1 })],
      [
        {
          root: "C:/boat",
          today: { down: 300 * MB, up: 20 * MB },
          month: { down: 2048 * MB, up: 50 * MB },
          most: { kind: "lfs", moved: { down: 250 * MB, up: 0 } },
        },
      ],
    );
    const value = (label: string) => pop.getByText(label).nextElementSibling;
    expect(value("Moved today in this repo")).toHaveTextContent("300 MB 20 MB");
    expect(value("Most of it: LFS files")).toHaveTextContent("250 MB");
    expect(value("Last 30 days")).toHaveTextContent("2.0 GB 50 MB");
  });
});
