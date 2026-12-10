import { render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, describe, expect, it } from "vitest";
import { dropToBaseline, fitForText } from "$lib/iconPlace";
import { ICONS } from "$lib/icons";
import { screenScale } from "$lib/screenScale.svelte";
import Icon from "./Icon.svelte";

// The test setup's text line: 17 px tall, baseline 13 px down, 9-row capitals centred 4.5 rows up.
const LINE = { height: 17, baseline: 13, capRows: 9, capMid: 4.5 };

afterEach(() => {
  screenScale.value = 1;
});

describe("Icon", () => {
  it("takes its text line's height and puts the drawing's ink centre on the capitals' centre", () => {
    const { container } = render(Icon, { name: "pull" });
    const icon = container.querySelector<HTMLElement>(".icon")!;
    expect([icon.style.width, icon.style.height]).toEqual(["11px", "17px"]);
    const placed = fitForText("pull", ICONS.pull, 1, LINE.capRows);
    const svg = icon.querySelector("svg")!;
    expect(svg.style.top).toBe(`${LINE.baseline - dropToBaseline(placed, LINE.capMid)}px`);
    expect(svg.getAttribute("viewBox")).toBe(`0 0 ${placed.icon.w} ${placed.icon.h}`);
    expect(svg.querySelectorAll("path[fill='currentColor']").length).toBe(placed.icon.parts.length);
  });

  it("draws a free icon in its own square, centred", () => {
    const { container } = render(Icon, { name: "chevronRight", size: 9, free: true });
    const icon = container.querySelector<HTMLElement>(".icon.free")!;
    expect([icon.style.width, icon.style.height]).toEqual(["9px", "9px"]);
    const svg = icon.querySelector("svg")!;
    expect(Number(svg.getAttribute("height")) / 2 + parseFloat(svg.style.top)).toBe(4.5);
  });

  it("redraws in device pixels when the screen's scale changes", () => {
    const { container } = render(Icon, { name: "add" });
    expect(container.querySelector("svg")!.getAttribute("viewBox")).toMatch(/^0 0 11 /);
    screenScale.value = 2;
    flushSync();
    const svg = container.querySelector("svg")!;
    expect(svg.getAttribute("viewBox")).toMatch(/^0 0 2[23] /);
    expect(Number(svg.getAttribute("width"))).toBe(Number(svg.getAttribute("viewBox")!.split(" ")[2]) / 2);
  });
});
