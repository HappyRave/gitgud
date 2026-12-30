import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import StatusLane from "./StatusLane.svelte";

const notice = (id: string) => ({ id, text: `Notice ${id}` });

describe("StatusLane", () => {
  it("closes its list once there is nothing more in it: Escape passes, and the next notice doesn't open it", async () => {
    const view = render(StatusLane, { notices: [notice("a"), notice("b")] });
    await fireEvent.click(screen.getByRole("button", { name: "1 more notice" }));
    expect(screen.getByRole("group", { name: "More notices" })).toHaveTextContent("Notice b");
    // `fireEvent` says false when a handler took the key.
    expect(await fireEvent.keyDown(window, { key: "Escape" })).toBe(false);
    expect(screen.queryByRole("group", { name: "More notices" })).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "1 more notice" }));
    await view.rerender({ notices: [notice("a")] });
    expect(await fireEvent.keyDown(window, { key: "Escape" })).toBe(true);

    await view.rerender({ notices: [notice("a"), notice("c")] });
    expect(screen.getByRole("button", { name: "1 more notice" })).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("group", { name: "More notices" })).toBeNull();
  });
});
