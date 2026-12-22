import { fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Failure } from "$lib/failure";
import { prefs, setGraphOrderPref } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import GraphOrderToggle from "./GraphOrderToggle.svelte";

describe("GraphOrderToggle", () => {
  afterEach(() => setGraphOrderPref("date"));

  it("starts on date order and switches every graph to ancestor order", async () => {
    const calls = mockCommands({ set_graph_order: () => null });
    render(GraphOrderToggle, { onerror: vi.fn() });
    expect(screen.getByRole("button", { name: "Date" })).toHaveAttribute("aria-pressed", "true");

    await fireEvent.click(screen.getByRole("button", { name: "Ancestor" }));

    expect(calls).toEqual([{ cmd: "set_graph_order", args: { order: "ancestor" } }]);
    expect(prefs.graphOrder).toBe("ancestor");
    expect(localStorage.getItem("gitgud.graph.order")).toBe("ancestor");
    expect(screen.getByRole("button", { name: "Ancestor" })).toHaveAttribute("aria-pressed", "true");
  });

  it("does nothing for the order already shown", async () => {
    const calls = mockCommands({ set_graph_order: () => null });
    render(GraphOrderToggle, { onerror: vi.fn() });
    await fireEvent.click(screen.getByRole("button", { name: "Date" }));
    expect(calls).toEqual([]);
  });

  it("reverts prefs.graphOrder and reports a failure", async () => {
    mockCommands({
      set_graph_order: () => {
        throw new Error("no session");
      },
    });
    const onerror = vi.fn();
    render(GraphOrderToggle, { onerror });
    await fireEvent.click(screen.getByRole("button", { name: "Ancestor" }));
    await vi.waitFor(() => expect(onerror).toHaveBeenCalledWith(new Failure("no session")));
    expect(prefs.graphOrder).toBe("date");
  });
});
