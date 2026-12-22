import { render } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import GlyphText from "./GlyphText.svelte";

describe("GlyphText", () => {
  it("draws glyphs as hidden svg icons between the text", () => {
    const { container } = render(GlyphText, { text: "Ctrl+↵ done" });
    const icon = container.querySelector(".icon");
    expect(icon?.getAttribute("aria-hidden")).toBe("true");
    // Fitted to the screen: at scale 1 an 11 px icon is drawn 11 device pixels wide.
    expect(icon?.querySelector("svg")?.getAttribute("viewBox")).toMatch(/^0 0 11 1[12]$/);
    expect(icon?.querySelectorAll("path").length).toBeGreaterThan(0);
    expect(container.textContent).toBe("Ctrl+ done");
  });
});
