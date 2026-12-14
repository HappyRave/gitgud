import { fireEvent } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installRadioKeys } from "./radioKeys";

describe("installRadioKeys", () => {
  let uninstall: () => void;
  const radio = (name: string) => document.querySelector<HTMLButtonElement>(`[data-n="${name}"]`)!;

  beforeEach(() => {
    document.body.innerHTML = `<div role="radiogroup">
      <button role="radio" data-n="a"></button><button role="radio" data-n="b" disabled></button><button role="radio" data-n="c"></button>
    </div><button data-n="other"></button>`;
    uninstall = installRadioKeys(document);
  });
  afterEach(() => {
    uninstall();
    document.body.innerHTML = "";
  });

  it("arrows pick the next enabled one and wrap, without reaching the pane around", async () => {
    const picked = vi.fn();
    const pane = vi.fn();
    radio("a").addEventListener("click", () => picked("a"));
    radio("c").addEventListener("click", () => picked("c"));
    window.addEventListener("keydown", pane);

    radio("a").focus();
    await fireEvent.keyDown(radio("a"), { key: "ArrowRight" });
    expect(radio("c")).toHaveFocus();
    await fireEvent.keyDown(radio("c"), { key: "ArrowDown" });
    expect(picked.mock.calls).toEqual([["c"], ["a"]]);
    expect(pane).not.toHaveBeenCalled();
    window.removeEventListener("keydown", pane);
  });

  it("leaves other buttons and chords alone", async () => {
    const pane = vi.fn();
    window.addEventListener("keydown", pane);
    await fireEvent.keyDown(radio("other"), { key: "ArrowRight" });
    await fireEvent.keyDown(radio("a"), { key: "ArrowDown", altKey: true });
    expect(pane).toHaveBeenCalledTimes(2);
    window.removeEventListener("keydown", pane);
  });
});
