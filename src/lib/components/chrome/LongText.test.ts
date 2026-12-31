import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import LongText, { LONG_TEXT } from "./LongText.svelte";

const button = () => screen.queryByRole("button", { name: "Show more" });

describe("LongText", () => {
  it("draws a text up to the limit whole", () => {
    const { container } = render(LongText, { text: "a".repeat(LONG_TEXT) });
    expect(container.textContent).toBe("a".repeat(LONG_TEXT));
    expect(button()).toBeNull();
  });

  it("says how much is hidden, and shows ten times more per click", async () => {
    const { container } = render(LongText, { text: "a".repeat(LONG_TEXT * 10 + 5) });
    expect(screen.getByText("… [18,005 characters hidden]")).toBeInTheDocument();
    await fireEvent.click(button()!);
    expect(screen.getByText("… [5 characters hidden]")).toBeInTheDocument();
    await fireEvent.click(button()!);
    expect(container.textContent).toBe("a".repeat(LONG_TEXT * 10 + 5));
  });

  it("starts near the first difference with the other version when the cut would hide it", async () => {
    const same = "s".repeat(5000);
    const text = `${same}NEW${"t".repeat(10)}`;
    const { container } = render(LongText, { text, other: `${same}OLD` });
    expect(container.textContent).toContain("[4,900 same characters hidden]");
    expect(container.textContent).toContain(`${"s".repeat(100)}NEWtttttttttt`);
    expect(button()).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Show them" }));
    expect(container.textContent).toBe(text);
  });

  it("cuts from the start when the difference shows anyway", () => {
    const { container } = render(LongText, { text: `a${"s".repeat(5000)}`, other: `b${"s".repeat(5000)}` });
    expect(container.textContent!.startsWith("asss")).toBe(true);
  });

  it("lets shortcuts through to the window, and keeps the focus where it is", async () => {
    render(LongText, { text: "a".repeat(LONG_TEXT + 1) });
    const onkey = vi.fn();
    window.addEventListener("keydown", onkey);
    await fireEvent.keyDown(button()!, { key: "Enter", ctrlKey: true });
    await fireEvent.keyDown(button()!, { key: "F7" });
    window.removeEventListener("keydown", onkey);
    expect(onkey).toHaveBeenCalledTimes(2);
    expect(await fireEvent.mouseDown(button()!)).toBe(false);
  });

  it("cuts another text again", async () => {
    const view = render(LongText, { text: "a".repeat(LONG_TEXT * 5) });
    await fireEvent.click(button()!);
    expect(button()).toBeNull();
    await view.rerender({ text: "b".repeat(LONG_TEXT * 5) });
    expect(button()).toBeInTheDocument();
  });
});
