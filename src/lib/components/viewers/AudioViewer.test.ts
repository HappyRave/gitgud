import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Failure } from "$lib/failure";
import { prefs } from "$lib/prefs.svelte";
import { sound } from "$lib/test/audio";
import { DISK, HEAD } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";
import AudioViewer from "./AudioViewer.svelte";

let fetched: string[];
let played: HTMLMediaElement[];

beforeEach(() => {
  prefs.viewer = {};
  prefs.volume = 0.8;
  fetched = [];
  played = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string) => {
      fetched.push(url);
      return new Response(new Blob(["RIFF"]), { status: 200 });
    }),
  );
  URL.createObjectURL = vi.fn(() => `blob:${fetched.length}`);
  URL.revokeObjectURL = vi.fn();
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function (this: HTMLMediaElement) {
    played.push(this);
    return Promise.resolve();
  });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("AudioViewer", () => {
  it("stacks both versions, never autoplays, and A/B swaps what plays at the same moment", async () => {
    mockCommands({
      audio_info: ({ version }) => (version === "head" ? sound({ duration: 2.4 }) : sound({ duration: 2.85, loudnessLufs: -15.6 })),
    });
    render(AudioViewer, { repoId: 1, path: "Audio/Horn.wav", before: HEAD, after: DISK });
    expect(await screen.findByText("HEAD · 2.40 s")).toBeInTheDocument();
    expect(screen.getByText("On disk · 2.85 s")).toBeInTheDocument();
    expect(screen.getByText("loudness +2.4 LU")).toHaveClass("d-mod");
    expect(played).toHaveLength(0);
    expect(fetched.every((u) => u.includes("/file?"))).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(played).toHaveLength(1);
    const b = played[0];
    b.currentTime = 1.5;
    await fireEvent.click(screen.getByRole("radio", { name: "A" }));
    expect(played).toHaveLength(2);
    expect(played[1]).not.toBe(b);
    expect(played[1].currentTime).toBe(1.5);
    expect(played[1].volume).toBe(0.8);
    expect(prefs.viewer["wav.ab"]).toBe("a");
  });

  it("seeks from where the waves start, not from the labels beside them", async () => {
    mockCommands({ audio_info: () => sound() });
    render(AudioViewer, { repoId: 1, path: "Audio/Horn.wav", before: null, after: DISK });
    const label = await screen.findByText("On disk · 2.00 s");
    const waves = document.querySelector<HTMLElement>(".waves")!;
    waves.getBoundingClientRect = () => new DOMRect(136, 0, 200, 40);
    await fireEvent.click(waves, { clientX: 236 });
    expect(screen.getByText("1.00 / 2.00 s")).toBeInTheDocument();
    await fireEvent.click(label, { clientX: 60 });
    expect(screen.getByText("0.00 / 2.00 s")).toBeInTheDocument();
  });

  it("plays AIFF through the decoded WAV and keeps the volume app-wide", async () => {
    mockCommands({ audio_info: () => sound() });
    render(AudioViewer, { repoId: 1, path: "Audio/Bell.aiff", before: null, after: DISK });
    await screen.findByText("On disk · 2.00 s");
    expect(fetched[0]).toContain("/audio?");
    expect(screen.queryByRole("radio", { name: "A" })).toBeNull();
    await fireEvent.input(screen.getByLabelText("Volume"), { target: { value: "0.3" } });
    expect(prefs.volume).toBe(0.3);
    expect(localStorage.getItem("gitgud.media.volume")).toBe("0.3");
  });

  it("shows the earlier version's failure in its lane and offers the LFS fetch", async () => {
    mockCommands({
      audio_info: ({ version }) => {
        if (version === "head") {
          throw new Failure("Audio/Horn.wav's LFS object isn't downloaded", "notDownloaded");
        }
        return sound({ duration: 2.85 });
      },
    });
    const onfetch = vi.fn(async () => {});
    const meta = { before: { size: 2048, lfs: true, hydrated: false }, after: { size: 4096, lfs: true, hydrated: true } };
    render(AudioViewer, { repoId: 1, path: "Audio/Horn.wav", before: HEAD, after: DISK, meta, onfetch });
    expect(await screen.findByText("On disk · 2.85 s")).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("HEAD can't load: Audio/Horn.wav's LFS object isn't downloaded");
    await fireEvent.click(screen.getByRole("button", { name: /Fetch LFS object/ }));
    expect(onfetch).toHaveBeenCalledWith("before", meta.before);
  });

  it("stops playing once its lanes are scrolled out of view", async () => {
    const watched: Element[] = [];
    let cross = (_: boolean) => {};
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(onchange: IntersectionObserverCallback) {
          cross = (isIntersecting) => onchange([{ isIntersecting } as IntersectionObserverEntry], this as never);
        }
        observe(el: Element) {
          watched.push(el);
        }
        disconnect() {}
      },
    );
    mockCommands({ audio_info: () => sound() });
    render(AudioViewer, { repoId: 1, path: "Audio/Horn.wav", before: null, after: DISK });
    await screen.findByText("On disk · 2.00 s");
    // An element with a box of its own: one drawn as `display: contents` never crosses anything.
    expect(watched.map((el) => el.className)).toEqual([expect.stringContaining("lanes")]);

    await fireEvent.click(screen.getByRole("button", { name: "Play" }));
    cross(true);
    expect(await screen.findByRole("button", { name: "Pause" })).toBeInTheDocument();
    cross(false);
    expect(await screen.findByRole("button", { name: "Play" })).toBeInTheDocument();
  });

  it("says why a file can't be decoded", async () => {
    mockCommands({
      audio_info: () => {
        throw new Error("Audio/x.wav: not a sound file this viewer can read (malformed stream)");
      },
    });
    render(AudioViewer, { repoId: 1, path: "Audio/x.wav", before: null, after: DISK });
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("not a sound file"));
  });
});
