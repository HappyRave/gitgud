import { fireEvent, render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChannelHeads } from "$lib/api";
import { prefs, setUpdateChannel } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { updates } from "$lib/updates/updates.svelte";
import { whatsNew } from "$lib/updates/whatsNew.svelte";
import UpdatesSection from "./UpdatesSection.svelte";

vi.mock("$lib/updates/version", async (actual) => {
  const real = await actual<typeof import("$lib/updates/version")>();
  return { ...real, APP_VERSION: "0.9.2-dev.352", BUILD_CHANNEL: "dev" };
});

const HEADS: ChannelHeads = {
  release: { version: "0.9.1", date: Date.UTC(2026, 11, 11) / 1000, notes: null, error: null },
  dev: { version: "0.9.2-dev.352", date: Date.UTC(2026, 11, 14) / 1000, notes: null, error: null },
  portable: false,
};

beforeEach(() => {
  localStorage.clear();
  prefs.updateChannel = "dev";
  updates.offer = null;
  updates.result = null;
  updates.heads = null;
  whatsNew.open = false;
});

describe("Settings › Updates on a dev build", () => {
  it("shows what each channel serves, with Dev in use", async () => {
    mockCommands({ update_channels: () => HEADS });
    render(UpdatesSection, { onclose: () => {} });
    expect(await screen.findByText("0.9.1")).toBeInTheDocument();
    expect(screen.getByLabelText("Dev channel")).toHaveTextContent("in use");
    expect(screen.getByRole("button", { name: "Dev" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByText(/newer than Release/)).toBeNull();
  });

  it("switches to Release at once, keeps this build, and offers going back as its own step", async () => {
    const calls = mockCommands({
      update_channels: () => HEADS,
      update_check: ({ older, channel }) =>
        older
          ? { version: "0.9.1", current: "0.9.2-dev.352", notes: null, portable: false, page: "p", channel, older }
          : null,
    });
    render(UpdatesSection, { onclose: () => {} });
    await screen.findByText("0.9.1");

    await fireEvent.click(screen.getByRole("button", { name: "Release" }));
    expect(localStorage.getItem("gitgud.update.channel")).toBe("release");
    expect(calls.find((c) => c.cmd === "update_check")?.args).toEqual({ manual: true, channel: "release", older: false });
    expect(updates.offer).toBeNull();
    expect(await screen.findByText(/newer than Release/)).toBeInTheDocument();
    expect(screen.getByLabelText("Release channel")).toHaveTextContent("chosen");

    await fireEvent.click(screen.getByRole("button", { name: "Downgrade to 0.9.1…" }));
    await vi.waitFor(() => expect(updates.offer?.older).toBe(true));
    expect(calls.at(-1)?.args).toEqual({ manual: true, channel: "release", older: true });
  });

  it("sends a portable copy to the release page instead", async () => {
    const calls = mockCommands({ update_channels: () => ({ ...HEADS, portable: true }), open_external_url: () => null });
    setUpdateChannel("release");
    render(UpdatesSection, { onclose: () => {} });
    await fireEvent.click(await screen.findByRole("button", { name: "Download 0.9.1…" }));
    expect(calls.find((c) => c.cmd === "open_external_url")?.args).toEqual({
      url: "https://github.com/HappyRave/gitgud/releases/tag/v0.9.1",
    });
  });

  it("says why the release page didn't open", async () => {
    mockCommands({ update_channels: () => ({ ...HEADS, portable: true }), open_external_url: () => Promise.reject("no browser") });
    setUpdateChannel("release");
    render(UpdatesSection, { onclose: () => {} });
    await fireEvent.click(await screen.findByRole("button", { name: "Download 0.9.1…" }));
    expect(await screen.findByText("no browser")).toBeInTheDocument();
  });

  it("says when Release can't be checked, with Retry", async () => {
    let fail = true;
    mockCommands({
      update_channels: () =>
        fail ? { ...HEADS, release: { version: null, date: null, notes: null, error: "offline" } } : HEADS,
    });
    setUpdateChannel("release");
    render(UpdatesSection, { onclose: () => {} });
    expect(await screen.findByText("offline")).toBeInTheDocument();
    fail = false;
    await fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText(/newer than Release/)).toBeInTheDocument();
  });

  it("opens a channel's notes in the What's new tab and closes Settings", async () => {
    mockCommands({ update_channels: () => HEADS });
    const onclose = vi.fn();
    render(UpdatesSection, { onclose });
    await screen.findByText("0.9.1");
    const [releaseNotes] = screen.getAllByRole("button", { name: "What's new" });
    await fireEvent.click(releaseNotes);
    expect(onclose).toHaveBeenCalled();
    expect(whatsNew).toMatchObject({ open: true, shown: true, version: "0.9.1" });
  });
});
