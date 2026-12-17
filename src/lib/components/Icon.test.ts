import { render } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import { ICONS } from "$lib/icons";
import Icon from "./Icon.svelte";

describe("Icon", () => {
  it("renders stroked icon paths inside its standard SVG viewBox", () => {
    const { container } = render(Icon, { name: "pull" });
    const icon = container.querySelector<HTMLElement>(".icon")!;
    expect([icon.style.width, icon.style.height]).toEqual(["11px", "11px"]);
    const svg = icon.querySelector("svg")!;
    expect(svg.getAttribute("viewBox")).toBe("0 0 11 11");
    expect(svg.querySelectorAll("path[stroke='currentColor']")).toHaveLength(ICONS.pull.parts.length);
  });

  it("renders a free icon at the requested size", () => {
    const { container } = render(Icon, { name: "chevronRight", size: 9, free: true });
    const icon = container.querySelector<HTMLElement>(".icon.free")!;
    expect([icon.style.width, icon.style.height]).toEqual(["9px", "9px"]);
    const svg = icon.querySelector("svg")!;
    expect(svg.getAttribute("width")).toBe("9");
    expect(svg.getAttribute("height")).toBe("9");
  });

  it("renders filled parts with tone and evenodd when configured", () => {
    const { container } = render(Icon, { name: "boxOn" });
    const paths = container.querySelectorAll("svg path");
    expect(paths[0].getAttribute("fill")).toBe("currentColor");
    expect(paths[1].getAttribute("stroke")).toBe("var(--icon-on)");
  });
});
