import { fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import ImageDiff from "./ImageDiff.svelte";

// The heatmap's worker, as the image diff drives it.
const heatmap = vi.hoisted(() => ({ pairs: 0, paints: [] as [string, number][], stopped: 0, fail: null as Promise<never> | null }));
vi.mock("$lib/viewers/heatmapWorker", () => ({
  HeatmapWorker: class {
    setPair() {
      heatmap.pairs++;
    }
    async paint(channel: string, gain: number) {
      heatmap.paints.push([channel, gain]);
      await heatmap.fail;
      return { bitmap: { close() {} }, changed: 2, maxDelta: 40 };
    }
    stop() {
      heatmap.stopped++;
    }
  },
}));

const BEFORE = { label: "HEAD", url: "http://gitgud.localhost/image?at=head" };
const AFTER = { label: "On disk", url: "http://gitgud.localhost/image?at=worktree" };

function load(img: HTMLElement, w: number, h: number) {
  Object.defineProperty(img, "naturalWidth", { value: w });
  Object.defineProperty(img, "naturalHeight", { value: h });
  return fireEvent.load(img);
}

/** Picks an entry of one of the pill's menus. */
async function choose(button: string, entry: string) {
  await fireEvent.click(screen.getByRole("button", { name: button }));
  await fireEvent.click(screen.getByRole("menuitemcheckbox", { name: entry }));
}

afterEach(() => vi.unstubAllGlobals());

describe("ImageDiff", () => {
  it("shows both versions side by side with their pixel size", async () => {
    render(ImageDiff, { before: BEFORE, after: AFTER });

    await load(screen.getByAltText("HEAD"), 2048, 2048);
    await load(screen.getByAltText("On disk"), 1024, 512);

    expect(screen.getByAltText("HEAD")).toHaveAttribute("src", BEFORE.url);
    expect(screen.getByText("2048 × 2048")).toBeInTheDocument();
    expect(screen.getByText("1024 × 512")).toBeInTheDocument();
  });

  it("keeps each side's action in every compare mode", async () => {
    const action = createRawSnippet((which: () => "before" | "after") => ({ render: () => `<button>Keep ${which()}</button>` }));
    render(ImageDiff, { before: BEFORE, after: AFTER, action });
    await load(screen.getByAltText("HEAD"), 10, 10);
    await load(screen.getByAltText("On disk"), 10, 10);
    for (const mode of ["Side by side", "Swipe", "Onion"]) {
      await fireEvent.click(screen.getByRole("radio", { name: mode }));
      expect(screen.getAllByRole("button", { name: /^Keep / }).map((b) => b.textContent), mode).toEqual(["Keep before", "Keep after"]);
    }
  });

  it("keeps the chosen mode and the version still shown when the other is replaced", async () => {
    const view = render(ImageDiff, { before: BEFORE, after: AFTER });
    await load(screen.getByAltText("HEAD"), 10, 10);
    await load(screen.getByAltText("On disk"), 10, 10);
    await fireEvent.click(screen.getByRole("radio", { name: "Onion" }));

    await view.rerender({ before: BEFORE, after: { label: "Other", url: `${AFTER.url}&v=2` } });
    expect(screen.getByRole("radio", { name: "Side by side" })).toBeChecked();
    expect(screen.getByText("10 × 10")).toBeInTheDocument();

    await load(screen.getByAltText("Other"), 12, 12);
    expect(screen.getByRole("radio", { name: "Onion" })).toBeChecked();
  });

  it("says why a version is missing, from the protocol's answer", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("t.png: this LFS version isn't downloaded", { status: 424 })));
    render(ImageDiff, { before: BEFORE, after: AFTER });

    await fireEvent.error(screen.getByAltText("HEAD"));

    expect(await screen.findByText("t.png: this LFS version isn't downloaded")).toBeInTheDocument();
    expect(screen.queryByAltText("HEAD")).toBeNull();
    expect(screen.getByRole("radio", { name: "Swipe" })).toBeDisabled();
  });

  it("swipe and onion overlay the two once both loaded", async () => {
    render(ImageDiff, { before: BEFORE, after: AFTER });
    expect(screen.getByRole("radio", { name: "Onion" })).toBeDisabled();
    await load(screen.getByAltText("HEAD"), 10, 10);
    await load(screen.getByAltText("On disk"), 10, 10);

    await fireEvent.click(screen.getByRole("radio", { name: "Swipe" }));
    expect(document.querySelector(".pair")).toHaveClass("swipe");
    await fireEvent.input(screen.getByRole("slider", { name: "Swipe position" }), { target: { value: "20" } });
    expect(screen.getByAltText("On disk").style.getPropertyValue("--cut")).toBe("20%");

    await fireEvent.click(screen.getByRole("radio", { name: "Onion" }));
    expect(screen.getByAltText("On disk")).toHaveStyle({ opacity: "0.2" });
  });

  it("swipes two images of different sizes across one box, each cut at the line", async () => {
    render(ImageDiff, { before: BEFORE, after: AFTER });
    await load(screen.getByAltText("HEAD"), 200, 400);
    await load(screen.getByAltText("On disk"), 400, 300);
    await fireEvent.click(screen.getByRole("radio", { name: "Swipe" }));

    const pair = document.querySelector(".pair") as HTMLElement;
    expect([pair.style.getPropertyValue("--w"), pair.style.getPropertyValue("--h")]).toEqual(["400", "400"]);
    const before = screen.getByAltText("HEAD");
    const after = screen.getByAltText("On disk");
    expect([before.style.width, before.style.height]).toEqual(["50%", "100%"]);
    expect([after.style.width, after.style.height]).toEqual(["100%", "75%"]);
    expect(pair).toHaveClass("swipe");
    // The line's place in the box, as a share of each image's own width.
    expect(before.style.getPropertyValue("--cut")).toBe("100%");
    expect(after.style.getPropertyValue("--cut")).toBe("50%");
  });

  it("supports channel isolation, zoom, pixelated, backdrop, and Diff mode", async () => {
    render(ImageDiff, {
      before: BEFORE,
      after: AFTER,
      path: "Art/Hero_D.dds",
      beforeMeta: { size: 2048, lfs: false, hydrated: true },
      afterMeta: { size: 1024, lfs: false, hydrated: true },
    });
    expect(screen.getByText("DDS · 1.0 KB smaller")).toBeInTheDocument();

    await load(screen.getByAltText("HEAD"), 32, 32);
    await load(screen.getByAltText("On disk"), 32, 32);

    expect(screen.getByRole("radio", { name: "Diff" })).toBeEnabled();

    await choose("Channels: RGBA", "Red");
    expect(screen.getByAltText("On disk").getAttribute("style")).toContain("-r");
    await fireEvent.click(screen.getByRole("button", { name: "Channels: Red" }));
    expect(screen.getByRole("menuitemcheckbox", { name: "Red" })).toBeChecked();
    await fireEvent.keyDown(window, { key: "Escape" });

    await choose("Backdrop: Checker", "Sharp pixels");
    expect(screen.getByAltText("On disk")).toHaveClass("pixelated");

    await choose("Backdrop: Checker", "Dark");
    expect(screen.getByAltText("On disk").closest(".frame")).toHaveClass("bg-dark");

    await fireEvent.click(screen.getByRole("button", { name: "Toggle fit zoom" }));
    expect(screen.getByRole("button", { name: "Toggle fit zoom" })).toHaveTextContent("100%");
    await fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(screen.getByRole("button", { name: "Toggle fit zoom" })).toHaveTextContent("200%");

    await fireEvent.click(screen.getByRole("radio", { name: "Diff" }));
    expect(screen.getByRole("radiogroup", { name: "Diff gain" })).toBeInTheDocument();
  });

  it("hands the worker each image pair once, and paints again on each channel or gain change", async () => {
    Object.assign(heatmap, { pairs: 0, paints: [], stopped: 0 });
    const shown = vi.fn();
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      transferFromImageBitmap: shown,
    } as unknown as ReturnType<HTMLCanvasElement["getContext"]>);
    render(ImageDiff, { before: BEFORE, after: AFTER });
    await load(screen.getByAltText("HEAD"), 8, 8);
    await load(screen.getByAltText("On disk"), 8, 8);

    await fireEvent.click(screen.getByRole("radio", { name: "Diff" }));
    await choose("Channels: RGBA", "Red");
    await fireEvent.click(screen.getAllByRole("radio", { name: /×/ }).at(-1)!);
    await vi.waitFor(() => expect(shown).toHaveBeenCalledTimes(3));
    expect(heatmap.pairs).toBe(1);
    expect(heatmap.paints).toEqual([
      ["rgba", 4],
      ["r", 4],
      ["r", 16],
    ]);
    expect(screen.getByText(/3\.13%/)).toBeInTheDocument();

    // The heatmap is per channel already: the channel filter must not tint it a second time.
    expect(screen.getByLabelText("Pixel difference heatmap").getAttribute("style") ?? "").not.toContain("filter");

    // Leaving Diff ends the worker and the pixels it holds.
    await fireEvent.click(screen.getByRole("radio", { name: "Side by side" }));
    expect(heatmap.stopped).toBe(1);
    vi.restoreAllMocks();
  });

  it("tries the pixel diff again on coming back to it, and never shows another pair's failure", async () => {
    let fail = (_: Error) => {};
    const failing = () => (heatmap.fail = new Promise<never>((_, reject) => (fail = reject)));
    const shown = vi.fn();
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      transferFromImageBitmap: shown,
    } as unknown as ReturnType<HTMLCanvasElement["getContext"]>);
    const view = render(ImageDiff, { before: BEFORE, after: AFTER });
    await load(screen.getByAltText("HEAD"), 8, 8);
    await load(screen.getByAltText("On disk"), 8, 8);

    failing();
    await fireEvent.click(screen.getByRole("radio", { name: "Diff" }));
    fail(new Error("out of memory"));
    expect(await screen.findByText("out of memory")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("radio", { name: "Side by side" }));
    failing();
    await fireEvent.click(screen.getByRole("radio", { name: "Diff" }));
    expect(screen.queryByText("out of memory")).toBeNull();

    heatmap.fail = null;
    await view.rerender({ before: BEFORE, after: { label: "Other", url: `${AFTER.url}&v=2` } });
    await load(screen.getByAltText("Other"), 8, 8);
    await vi.waitFor(() => expect(shown).toHaveBeenCalledTimes(1));
    fail(new Error("the old pair's"));
    await new Promise((r) => setTimeout(r));
    expect(screen.queryByText("the old pair's")).toBeNull();
    vi.restoreAllMocks();
  });

  it("gates unhydrated LFS images above 25 MiB behind an explicit Fetch button", async () => {
    const onfetch = vi.fn(async () => {});
    const largeMeta = { size: 30 * 1024 * 1024, lfs: true, oid: "ab".repeat(32), hydrated: false };
    render(ImageDiff, {
      before: BEFORE,
      after: AFTER,
      path: "Art/Big.exr",
      beforeMeta: { size: 1024, lfs: true, oid: "cd".repeat(32), hydrated: true },
      afterMeta: largeMeta,
      onfetch,
    });

    expect(screen.queryByAltText("On disk")).toBeNull();
    expect(screen.getByAltText("HEAD")).toBeInTheDocument();
    expect(screen.getByText("Not downloaded")).toBeInTheDocument();
    expect(screen.getByText("Downloaded")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Fetch LFS object (30 MB)" }));
    expect(onfetch).toHaveBeenCalledWith("after", largeMeta);
  });

  it("computes swipe mix relative to .pair and resets zoom when path changes", async () => {
    const view = render(ImageDiff, { before: BEFORE, after: AFTER, path: "Art/One.png" });
    await load(screen.getByAltText("HEAD"), 100, 100);
    await load(screen.getByAltText("On disk"), 100, 100);

    await fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(screen.getByRole("button", { name: "Toggle fit zoom" })).toHaveTextContent("200%");
    await view.rerender({ before: BEFORE, after: AFTER, path: "Art/Two.png" });
    expect(screen.getByRole("button", { name: "Toggle fit zoom" })).toHaveTextContent("Fit");

    await load(screen.getByAltText("HEAD"), 100, 100);
    await load(screen.getByAltText("On disk"), 100, 100);
    await fireEvent.click(screen.getByRole("radio", { name: "Swipe" }));

    const stack = document.querySelector(".stack") as HTMLElement;
    const pair = document.querySelector(".pair") as HTMLElement;
    vi.spyOn(stack, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 1000, 200));
    vi.spyOn(pair, "getBoundingClientRect").mockReturnValue(new DOMRect(400, 0, 200, 200));

    await fireEvent.pointerDown(stack, { button: 0, clientX: 550 });
    expect(screen.getByAltText("On disk").style.getPropertyValue("--cut")).toBe("75%");
    await fireEvent.pointerUp(window);
  });
});
