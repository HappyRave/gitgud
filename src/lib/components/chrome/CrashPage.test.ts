import { fireEvent, render, screen } from "@testing-library/svelte";
import { expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import CrashPage from "./CrashPage.svelte";

it("names what broke, copies its stack, and still lets the window close", async () => {
  const calls = mockCommands({ "plugin:window|is_maximized": () => false, "plugin:window|close": () => null });
  const writeText = vi.fn(() => Promise.resolve());
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  render(CrashPage, { error: { message: "\nlayout is undefined\nat x", stack: "Error: layout is undefined\n  at Graph" } });

  expect(screen.getByRole("alert")).toHaveTextContent("layout is undefined · App");
  expect(screen.getByRole("button", { name: "Reload gitgud" })).toBeInTheDocument();
  await fireEvent.click(screen.getByRole("button", { name: "Copy details" }));
  expect(await screen.findByRole("button", { name: "Copied" })).toBeInTheDocument();
  expect(writeText).toHaveBeenCalledWith(expect.stringMatching(/^gitgud .+, App\nError: layout is undefined\n {2}at Graph$/));

  await fireEvent.click(screen.getByRole("button", { name: "Close" }));
  expect(calls.at(-1)?.cmd).toBe("plugin:window|close");
});
