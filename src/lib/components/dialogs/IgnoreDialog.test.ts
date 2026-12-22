import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import IgnoreDialog from "./IgnoreDialog.svelte";

const options = () => screen.getAllByRole("radio").map((r) => r.closest("label")?.querySelector(".ab")?.textContent);

describe("IgnoreDialog", () => {
  it("offers the file, its folder and its type, and ignores what's picked", async () => {
    const onignore = vi.fn();
    render(IgnoreDialog, { path: "Logs/run/out.log", onignore, oncancel: vi.fn() });
    expect(options()).toEqual(["Logs/run/out.log", "Logs/run/", "*.log"]);

    await fireEvent.click(screen.getByRole("radio", { name: /Everything in its folder/ }));
    await fireEvent.click(screen.getByRole("button", { name: /Ignore/ }));
    expect(onignore).toHaveBeenCalledWith("folder");
  });

  it("leaves out a folder for a file at the root, and a type for a name without one", () => {
    render(IgnoreDialog, { path: "notes", onignore: vi.fn(), oncancel: vi.fn() });
    expect(options()).toEqual(["notes"]);
  });

  it("waits while something else runs", async () => {
    const onignore = vi.fn();
    render(IgnoreDialog, { path: "a.txt", busy: true, onignore, oncancel: vi.fn() });
    await fireEvent.submit(screen.getByRole("button", { name: /Ignore/ }).closest("form")!);
    expect(onignore).not.toHaveBeenCalled();
  });
});
