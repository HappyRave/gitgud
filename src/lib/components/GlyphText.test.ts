import { render } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import GlyphText from "./GlyphText.svelte";

describe("GlyphText", () => {
  it("draws glyphs as hidden svg icons between the text", () => {
    const { container } = render(GlyphText, { text: "Ctrl+↵ done" });
    const svg = container.querySelector("svg.icon");
    expect(svg?.getAttribute("aria-hidden")).toBe("true");
    expect(svg?.getAttribute("viewBox")).toBe("0 0 11 11");
    expect(svg?.querySelectorAll("path").length).toBeGreaterThan(0);
    expect(container.textContent).toBe("Ctrl+ done");
  });
});
