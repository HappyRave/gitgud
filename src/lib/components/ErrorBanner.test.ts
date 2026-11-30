import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import ErrorBanner from "./ErrorBanner.svelte";

const LOCKED_REF = "error: cannot lock ref 'refs/remotes/origin/feature/x': exists";

describe("ErrorBanner", () => {
  it("offers the fix the explanation names", async () => {
    const onfix = vi.fn();
    render(ErrorBanner, { message: LOCKED_REF, onfix });
    await fireEvent.click(screen.getByRole("button", { name: "Fetch & prune" }));
    expect(onfix).toHaveBeenCalledWith("fetchPrune");
  });

  it("leaves out a fix the host can't do", () => {
    render(ErrorBanner, { message: LOCKED_REF, onfix: vi.fn(), fixes: ["settings"] });
    expect(screen.queryByRole("button", { name: "Fetch & prune" })).not.toBeInTheDocument();
  });
});
