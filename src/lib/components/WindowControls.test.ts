import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import WindowControls from "./WindowControls.svelte";

describe("WindowControls", () => {
  it("minimizes, toggles maximize and closes the main window, and follows its maximized state", async () => {
    let maximized = false;
    const calls = mockCommands({
      "plugin:window|is_maximized": () => maximized,
      "plugin:window|minimize": () => null,
      "plugin:window|toggle_maximize": () => null,
      "plugin:window|close": () => null,
    });
    render(WindowControls);

    expect(await screen.findByRole("button", { name: "Maximize" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Minimize" }));
    await fireEvent.click(screen.getByRole("button", { name: "Maximize" }));
    await fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(calls.filter((c) => c.cmd !== "plugin:window|is_maximized")).toEqual([
      { cmd: "plugin:window|minimize", args: { label: "main" } },
      { cmd: "plugin:window|toggle_maximize", args: { label: "main" } },
      { cmd: "plugin:window|close", args: { label: "main" } },
    ]);

    maximized = true;
    await fireEvent(window, new Event("resize"));
    expect(await screen.findByRole("button", { name: "Restore" })).toBeInTheDocument();
  });
});
