import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import MergeSummary from "./MergeSummary.svelte";

describe("MergeSummary", () => {
  it("Ctrl+Enter commits only when the button would", async () => {
    const oncommit = vi.fn();
    const view = render(MergeSummary, { conflicts: [], message: "Merge feature", unconfirmedCount: 2, oncommit });
    const box = screen.getByRole("textbox", { name: "Merge commit message" });
    const button = screen.getByRole("button", { name: /Commit merge/ });
    const press = () => fireEvent.keyDown(box, { key: "Enter", ctrlKey: true });

    for (const blocked of [{ unconfirmedCount: 2 }, { unconfirmedCount: 0, busy: true }, { busy: false, message: "  " }]) {
      await view.rerender(blocked);
      expect(button).toBeDisabled();
      await press();
    }
    expect(oncommit).not.toHaveBeenCalled();

    await view.rerender({ message: "Merge feature" });
    expect(button).toBeEnabled();
    await press();
    expect(oncommit).toHaveBeenCalledTimes(1);
  });
});
