import { render } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import LanguageBar from "./LanguageBar.svelte";

const code = [
  { name: "C#", bytes: 71, files: 3 },
  { name: "HLSL", bytes: 29, files: 1 },
];

describe("LanguageBar", () => {
  it("draws a part per language and names the biggest", () => {
    const { container } = render(LanguageBar, { code, text: true });
    expect(container.querySelectorAll("i")).toHaveLength(2);
    expect(container).toHaveTextContent("C# 71%");
  });

  it("is the bar alone without text, and nothing without code", async () => {
    const { container, rerender } = render(LanguageBar, { code, text: false });
    expect(container.querySelectorAll("i")).toHaveLength(2);
    expect(container.textContent?.trim()).toBe("");
    await rerender({ code: [], text: true });
    expect(container.querySelector("span")).toBeNull();
  });
});
