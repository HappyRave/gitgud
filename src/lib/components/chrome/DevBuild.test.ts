import { fireEvent, render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { prefs } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { closeWhatsNew, whatsNew } from "$lib/updates/whatsNew.svelte";
import type { Note } from "../../../build/changelog.ts";
import TabBar from "./TabBar.svelte";
import UpdateDialog from "$lib/components/dialogs/UpdateDialog.svelte";
import WhatsNewView from "./WhatsNewView.svelte";

vi.mock("$lib/updates/version", async (actual) => {
  const real = await actual<typeof import("$lib/updates/version")>();
  return { ...real, APP_VERSION: "0.10.1-dev.371", BUILD_CHANNEL: "dev" };
});

const note = (version: string, over: Partial<Note> = {}): Note => ({
  version,
  channel: version.includes("-dev.") ? "dev" : "release",
  date: "2026-12-20",
  summary: `About ${version}.`,
  items: [],
  built: null,
  html: `<p>About ${version}.</p>`,
  ...over,
});

beforeEach(() => {
  mockCommands({ "plugin:window|is_maximized": () => false });
  closeWhatsNew();
});

describe("a dev build", () => {
  it("says so in the title bar, with a dot until its notes are opened", async () => {
    render(TabBar, { tabs: [], activePath: null, onselect: () => {}, onclose: () => {}, onadd: () => {}, onquickswitch: () => {} });
    const chip = screen.getByRole("button", { name: "Dev build 0.10.1-dev.371: what's new" });
    expect(chip).toHaveClass("fresh");
    await fireEvent.click(chip);
    expect(whatsNew).toMatchObject({ open: true, shown: true });
    expect(prefs.notesSeen).toBe("0.10.1-dev.371");
    expect(chip).not.toHaveClass("fresh");
  });

  it("shows the What's new tab after Library, selected over it while shown", async () => {
    const onwhatsnew = vi.fn();
    const onclosewhatsnew = vi.fn();
    const props = { tabs: [], activePath: null, onselect: () => {}, onclose: () => {}, onadd: () => {}, onquickswitch: () => {} };
    const { rerender } = render(TabBar, { ...props, whatsNew: "shown", onwhatsnew, onclosewhatsnew });
    expect(screen.getByRole("tab", { name: "What's new" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "false");
    await rerender({ ...props, whatsNew: "open", onwhatsnew, onclosewhatsnew });
    await fireEvent.click(screen.getByRole("tab", { name: "What's new" }));
    expect(onwhatsnew).toHaveBeenCalled();
    await fireEvent(screen.getByRole("tab", { name: "What's new" }), new MouseEvent("auxclick", { button: 1, bubbles: true }));
    expect(onclosewhatsnew).toHaveBeenCalledTimes(1);
    await fireEvent.click(screen.getByRole("button", { name: "Close What's new" }));
    expect(onclosewhatsnew).toHaveBeenCalledTimes(2);
  });

  it("is the only tab selected when opened from a repo", async () => {
    const tabs = [{ path: "C:/work/boat", name: "boat", dirtyCount: 0, locksHeld: 0 }];
    const props = { tabs, activePath: "C:/work/boat", onselect: () => {}, onclose: () => {}, onadd: () => {}, onquickswitch: () => {} };
    const { rerender } = render(TabBar, { ...props, whatsNew: "shown" });
    expect(screen.getAllByRole("tab", { selected: true })).toEqual([screen.getByRole("tab", { name: "What's new" })]);
    await rerender({ ...props, whatsNew: "open" });
    expect(screen.getAllByRole("tab", { selected: true })).toEqual([screen.getByRole("tab", { name: "boat" })]);
  });

  it("lists its dev builds since the release, and reads a release's notes", async () => {
    const notes = [
      note("0.10.1-dev.371", { built: "locally", html: "<ul><li>Complete the shortcut sheet</li></ul>" }),
      note("0.10.1-dev.366", { built: "actions" }),
      note("0.10.0", { html: "<p>Channels.</p><h2>Highlights</h2>" }),
      note("0.9.1"),
    ];
    whatsNew.version = "dev";
    render(WhatsNewView, { notes });
    expect(screen.getByRole("heading", { name: "Dev builds since 0.10.0" })).toBeInTheDocument();
    expect(screen.getByText("Complete the shortcut sheet")).toBeInTheDocument();
    expect(screen.getByText(/built locally/)).toBeInTheDocument();
    expect(screen.getByText(/built by GitHub Actions/)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /0\.9\.1/ }));
    expect(screen.getByRole("heading", { name: "gitgud 0.9.1" })).toBeInTheDocument();
  });

  it("asks before going back to the release, without a skip", () => {
    render(UpdateDialog, {
      offer: { version: "0.10.0", current: "0.10.1-dev.371", notes: null, portable: false, page: "p", channel: "release", older: true },
      onskip: () => {},
      onlater: () => {},
    });
    expect(screen.getByRole("heading", { name: "Downgrade to 0.10.0?" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Install 0\.10\.0 and restart/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Cancel/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Skip this version" })).toBeNull();
    expect(screen.getByText("To reinstall this build, switch to the Dev channel.")).toBeInTheDocument();
  });
});
