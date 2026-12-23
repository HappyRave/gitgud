import { fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet } from "svelte";
import { describe, expect, it, vi } from "vitest";
import Dialog from "./Dialog.svelte";

const body = createRawSnippet(() => ({ render: () => "<p>body</p>" }));

describe("Dialog", () => {
  it("takes the focus from what it covers, and gives it back", async () => {
    const behind = document.body.appendChild(document.createElement("button"));
    behind.focus();
    const view = render(Dialog, { title: "Over", oncancel: () => {}, children: body });
    expect(screen.getByRole("dialog", { name: "Over" })).toContainElement(document.activeElement as HTMLElement);
    view.unmount();
    expect(behind).toHaveFocus();
    behind.remove();
  });

  it("ignores Escape while suspended", async () => {
    const oncancel = vi.fn();
    const view = render(Dialog, { title: "Suspended", suspended: true, oncancel, children: body });

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(oncancel).not.toHaveBeenCalled();

    await view.rerender({ suspended: false });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(oncancel).toHaveBeenCalledOnce();
  });

  it("closes only the topmost stacked dialog on Escape", async () => {
    const oncancel1 = vi.fn();
    const oncancel2 = vi.fn();
    render(Dialog, { title: "Bottom", oncancel: oncancel1, children: body });
    const top = render(Dialog, { title: "Top", oncancel: oncancel2, children: body });

    await screen.findByRole("dialog", { name: "Top" });
    await fireEvent.keyDown(window, { key: "Escape" });

    expect(oncancel2).toHaveBeenCalledOnce();
    expect(oncancel1).not.toHaveBeenCalled();

    top.unmount();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(oncancel1).toHaveBeenCalledOnce();
  });
});
