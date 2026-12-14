import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import StashDialog from "./StashDialog.svelte";

const save = () => fireEvent.click(screen.getByRole("button", { name: /Stash changes/ }));

describe("StashDialog", () => {
  it("names the one file it takes, and lists several", async () => {
    const onsave = vi.fn();
    const view = render(StashDialog, { branch: "main", paths: ["Assets/a.cs"], hasUntracked: true, onsave, oncancel: vi.fn() });
    expect(screen.getByRole("dialog", { name: "Stash only a.cs" })).toBeInTheDocument();
    expect(screen.queryByRole("checkbox")).toBeNull();
    await save();
    expect(onsave).toHaveBeenCalledWith(null, false);
    view.unmount();

    render(StashDialog, { branch: "main", paths: ["Assets/a.cs", "b.txt"], onsave, oncancel: vi.fn() });
    expect(screen.getByRole("dialog", { name: "Stash only 2 files" })).toBeInTheDocument();
    expect(screen.getByTitle("b.txt")).toBeInTheDocument();
  });

  it("stashes everything with a message and the untracked files when asked", async () => {
    const onsave = vi.fn();
    render(StashDialog, { branch: "main", hasUntracked: true, onsave, oncancel: vi.fn() });
    expect(screen.getByRole("dialog", { name: "Stash changes on main" })).toBeInTheDocument();
    await fireEvent.input(screen.getByRole("textbox", { name: "Stash message" }), { target: { value: " half done " } });
    await fireEvent.click(screen.getByRole("checkbox"));
    await save();
    expect(onsave).toHaveBeenCalledWith("half done", true);
  });
});
