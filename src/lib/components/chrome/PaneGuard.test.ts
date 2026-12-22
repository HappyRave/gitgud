import { fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet, tick } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import PaneGuard from "./PaneGuard.svelte";

let broken = true;
const children = createRawSnippet(() => ({
  render: () => {
    if (broken) {
      throw new Error("each_key_duplicate\nhttps://svelte.dev/e/each_key_duplicate");
    }
    return "<p>All the entries</p>";
  },
}));

describe("PaneGuard", () => {
  beforeEach(() => {
    broken = true;
    vi.spyOn(console, "error").mockImplementation(() => {});
  });

  it("shows a card in a broken pane's place, and loads the pane again on request", async () => {
    render(PaneGuard, { what: "The op log", children });

    expect(screen.getByRole("alert")).toHaveTextContent("The op log can't be shown");
    expect(screen.getByText("each_key_duplicate · Op log")).toBeInTheDocument();
    expect(console.error).toHaveBeenCalledWith("The op log broke:", expect.any(Error));

    broken = false;
    await fireEvent.click(screen.getByRole("button", { name: "Reload this pane" }));
    expect(screen.getByText("All the entries")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("tries again by itself when the pane has something else to show", async () => {
    const { rerender } = render(PaneGuard, { what: "The commit", of: "a", children });
    broken = false;
    await rerender({ of: "a" });
    expect(screen.getByRole("alert")).toBeInTheDocument();

    await rerender({ of: "b" });
    await tick();
    expect(screen.getByText("All the entries")).toBeInTheDocument();
  });

  it("copies the version and the stack", async () => {
    const write = vi.fn((_: string) => Promise.resolve());
    Object.assign(navigator, { clipboard: { writeText: write } });
    render(PaneGuard, { what: "The op log", children });

    await fireEvent.click(screen.getByRole("button", { name: "Copy details" }));

    expect(await screen.findByRole("button", { name: "Copied" })).toBeInTheDocument();
    expect(write.mock.calls[0][0]).toMatch(/^gitgud \S+, Op log\nError: each_key_duplicate/);
  });

  it("lets a broken dialog be closed", async () => {
    const onclose = vi.fn(() => {
      broken = false;
    });
    render(PaneGuard, { what: "This dialog", onclose, children });

    await fireEvent.click(screen.getByRole("button", { name: "Close" }));

    expect(onclose).toHaveBeenCalledOnce();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
