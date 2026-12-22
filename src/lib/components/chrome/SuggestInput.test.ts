import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import SuggestInput from "./SuggestInput.svelte";

const FOLDERS = ["Projects", "VEX", "VEX / Games", "VEX / Managers"];

const options = () => screen.queryAllByRole("option").map((o) => o.textContent?.trim());

describe("SuggestInput", () => {
  it("lists every suggestion on focus and filters as you type", async () => {
    render(SuggestInput, { suggestions: FOLDERS, label: "Folder" });
    const input = screen.getByLabelText("Folder");
    await fireEvent.focus(input);
    expect(options()).toEqual(FOLDERS);

    await fireEvent.input(input, { target: { value: "man" } });
    expect(options()).toEqual(["VEX / Managers"]);
  });

  it("picks with a click or arrows + Enter, then closes", async () => {
    render(SuggestInput, { suggestions: FOLDERS, label: "Folder" });
    const input = screen.getByLabelText("Folder");
    await fireEvent.focus(input);
    await fireEvent.click(screen.getByRole("option", { name: "VEX / Games" }));
    expect(input).toHaveValue("VEX / Games");
    expect(options()).toEqual([]);

    await fireEvent.input(input, { target: { value: "vex" } });
    await fireEvent.keyDown(input, { key: "ArrowDown" });
    await fireEvent.keyDown(input, { key: "ArrowDown" });
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(input).toHaveValue("VEX / Games");
  });

  it("Esc closes the list without reaching the window (the dialog stays open)", async () => {
    let reached = false;
    const onWindowKey = () => (reached = true);
    window.addEventListener("keydown", onWindowKey);
    render(SuggestInput, { suggestions: FOLDERS, label: "Folder" });
    const input = screen.getByLabelText("Folder");
    await fireEvent.focus(input);
    await fireEvent.keyDown(input, { key: "Escape" });
    window.removeEventListener("keydown", onWindowKey);
    expect(options()).toEqual([]);
    expect(reached).toBe(false);
  });

  it("draws at most 100 rows and says how many more match", async () => {
    const many = Array.from({ length: 250 }, (_, i) => `Assets/Scenes/S${i}.unity`);
    render(SuggestInput, { suggestions: many, label: "Scene" });
    await fireEvent.focus(screen.getByLabelText("Scene"));
    expect(options()).toHaveLength(100);
    expect(screen.getByText("150 more · keep typing")).toBeInTheDocument();
  });

  it("keeps typed text that matches nothing", async () => {
    render(SuggestInput, { suggestions: FOLDERS, label: "Folder" });
    const input = screen.getByLabelText("Folder");
    await fireEvent.input(input, { target: { value: "Studio / VR" } });
    expect(options()).toEqual([]);
    expect(input).toHaveValue("Studio / VR");
  });
});
