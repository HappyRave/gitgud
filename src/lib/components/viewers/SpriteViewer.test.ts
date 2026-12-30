import { fireEvent, render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it } from "vitest";
import type { Sprite } from "$lib/api";
import { prefs, viewerChoice } from "$lib/prefs.svelte";
import { DISK, HEAD } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";
import { SPRITE_LAYERS } from "$lib/viewers/sprites";
import SpriteViewer from "./SpriteViewer.svelte";

const sp = (name: string, x: number, border = 0): Sprite => ({ name, rect: [x, 0, 32, 32], pivot: [0.5, 0.5], border: [border, 0, 0, 0] });

async function loadImage(name: string, w: number, h: number) {
  const img = screen.getByRole("img", { name });
  Object.defineProperty(img, "naturalWidth", { configurable: true, value: w });
  Object.defineProperty(img, "naturalHeight", { configurable: true, value: h });
  await fireEvent.load(img);
}

async function loadImages() {
  await loadImage("HEAD texture", 128, 32);
  await loadImage("On disk texture", 128, 32);
}

beforeEach(() => {
  prefs.viewer = {};
});

describe("SpriteViewer", () => {
  it("draws a side's own file when it isn't the viewer's", async () => {
    mockCommands({ sprite_sheet: () => ({ mode: "single", before: [], after: [], changes: [] }) });
    render(SpriteViewer, { repoId: 1, path: "UI/HUD.png", before: { ...HEAD, path: "UI/Old.png" }, after: DISK });
    const src = async (name: string) => new URL((await screen.findByRole<HTMLImageElement>("img", { name })).src).searchParams.get("path");
    expect(await src("HEAD texture")).toBe("UI/Old.png");
    expect(await src("On disk texture")).toBe("UI/HUD.png");
  });

  it("draws each version's slices tinted by change and always shows a changed 9-slice border", async () => {
    const calls = mockCommands({
      sprite_sheet: () => ({
        mode: "multiple",
        before: [sp("anchor", 0), sp("raft", 64)],
        after: [sp("anchor", 0, 4), sp("fuel", 96)],
        changes: [
          { name: "anchor", kinds: ["border"], note: "9-slice border changed" },
          { name: "fuel", kinds: ["added"], note: "32×32" },
          { name: "raft", kinds: ["removed"], note: "" },
        ],
      }),
    });
    render(SpriteViewer, { repoId: 1, path: "UI/HUD.png", before: HEAD, after: DISK });
    expect(await screen.findByText("Sprite sheet · 2 slices")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "sprite_sheet")?.args).toEqual({ id: 1, texture: "UI/HUD.png", before: "head", after: "worktree" });
    await loadImages();
    expect(screen.getByRole("img", { name: "raft removed" })).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "fuel added" })).toBeInTheDocument();
    expect(screen.getAllByRole("img", { name: "anchor changed" })).toHaveLength(2);
    const after = screen.getByLabelText("On disk slices");
    expect(after.querySelector("rect")).toHaveAttribute("y", "0");
    expect(after.querySelectorAll(".nine")).toHaveLength(1);

    await fireEvent.click(screen.getByRole("radio", { name: "Pivots" }));
    expect(after.querySelectorAll("circle")).toHaveLength(2);
    expect(viewerChoice("Other.png", "sprites", SPRITE_LAYERS)).toBe("pivots");
    await fireEvent.click(screen.getByRole("radio", { name: "Pixels" }));
    expect(screen.queryByLabelText("On disk slices")).toBeNull();
  });

  it("swipes two textures of different sizes across one box, each cut at the line", async () => {
    mockCommands({ sprite_sheet: () => ({ mode: "multiple", before: [sp("a", 0)], after: [sp("a", 0)], changes: [] }) });
    render(SpriteViewer, { repoId: 1, path: "UI/HUD.png", before: HEAD, after: DISK });
    await screen.findByText("Sprite sheet · 1 slices");
    expect(screen.getByRole("radio", { name: "Swipe" })).toBeDisabled();
    await loadImage("HEAD texture", 64, 128);
    await loadImage("On disk texture", 128, 96);
    await fireEvent.click(screen.getByRole("radio", { name: "Swipe" }));

    const pages = document.querySelector(".pages") as HTMLElement;
    expect([pages.style.getPropertyValue("--w"), pages.style.getPropertyValue("--h")]).toEqual(["128", "128"]);
    const [before, after] = [...document.querySelectorAll<HTMLElement>(".sheet")];
    expect([before.style.width, before.style.height]).toEqual(["50%", "100%"]);
    expect([after.style.width, after.style.height]).toEqual(["100%", "75%"]);
    // The line's place in the box, as a share of each texture's own width.
    expect(before.style.getPropertyValue("--cut")).toBe("100%");
    expect(after.style.getPropertyValue("--cut")).toBe("50%");
  });

  it("keeps the slices on a texture shrunk to the height limit", async () => {
    mockCommands({ sprite_sheet: () => ({ mode: "multiple", before: [sp("a", 0)], after: [sp("a", 0)], changes: [] }) });
    render(SpriteViewer, { repoId: 1, path: "UI/HUD.png", before: HEAD, after: DISK });
    await screen.findByText("Sprite sheet · 1 slices");
    await loadImage("HEAD texture", 64, 128);
    await loadImage("On disk texture", 128, 128);

    // As wide as the texture is at 560 px tall: the slices are stretched over this box.
    const widths = () => [...document.querySelectorAll<HTMLElement>(".canvas")].map((c) => c.style.maxWidth);
    expect(widths()).toEqual(["280px", "560px"]);
    await fireEvent.click(screen.getByRole("radio", { name: "Swipe" }));
    expect(widths()).toEqual(["", ""]);
  });

  it("shows a plain texture without slice controls", async () => {
    mockCommands({ sprite_sheet: () => ({ mode: "none", before: [], after: [], changes: [] }) });
    render(SpriteViewer, { repoId: 1, path: "Art/rock.png", before: HEAD, after: DISK });
    expect(await screen.findByText("not imported as sprites")).toBeInTheDocument();
    expect(screen.queryByRole("radio", { name: "Slices" })).toBeNull();
  });
});
