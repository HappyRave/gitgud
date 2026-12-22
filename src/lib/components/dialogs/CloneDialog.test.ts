import { fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import type { HostRepos, RepoHost } from "$lib/api";
import { cloneTask, type CloneRequest } from "$lib/library/clone.svelte";
import type { WireFailure } from "$lib/failure";
import { jobCenter } from "$lib/jobs/center.svelte";
import CloneDialog from "./CloneDialog.svelte";

afterEach(() => {
  for (const j of jobCenter.live) {
    jobCenter.upsert({ ...j, state: "done", endedAt: 1 });
  }
  jobCenter.forget();
});

const signedOut = ({ host }: { host: RepoHost }): HostRepos => ({ host, access: "signedOut", account: null, repos: [] });

const listed = (host: RepoHost, names: string[]): HostRepos => ({
  host,
  access: "listed",
  account: "me",
  repos: names.map((n, i) => ({
    fullName: n,
    httpsUrl: `https://me@${host}.org/${n}.git`,
    sshUrl: `git@${host}.org:${n}.git`,
    description: "",
    private: true,
    updated: `2026-0${9 - i}-01T00:00:00Z`,
  })),
});

describe("CloneDialog", () => {
  it("offers the existing Library folders in the folder field", async () => {
    mockCommands({ remote_repos: signedOut });
    render(CloneDialog, { folders: ["Studio", "Studio / VR"], onstart: vi.fn(), oncancel: vi.fn() });
    await fireEvent.focus(screen.getByLabelText("Library folder"));
    expect(screen.getAllByRole("option").map((o) => o.textContent?.trim())).toEqual(["Studio", "Studio / VR"]);
  });

  it("starts the clone, shows the pull's progress line, and Esc hides it without cancelling", async () => {
    let rejectClone!: (err: WireFailure) => void;
    const calls = mockCommands({
      "plugin:dialog|open": () => "D:/Work/boat",
      clone_repo: () => new Promise((_, rej) => (rejectClone = rej)),
      cancel_clone: () => {
        rejectClone({ kind: "cancelled", message: "cancelled" });
        return true;
      },
      remote_repos: signedOut,
    });
    const oncancel = vi.fn();
    const onstart = vi.fn((request: CloneRequest) => cloneTask.run(request));
    render(CloneDialog, { onstart, oncancel });

    await fireEvent.input(screen.getByLabelText("Repository URL"), {
      target: { value: "https://github.com/org/boat.git" },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    await vi.waitFor(() => expect(screen.getByLabelText("Destination folder")).toHaveValue("D:/Work/boat"));

    await fireEvent.click(screen.getByRole("button", { name: /^Clone/ }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "clone_repo")?.args).toEqual({
        url: "https://github.com/org/boat.git",
        dest: "D:/Work/boat",
        folderPath: null,
        longPaths: true,
        lfsPartial: true,
      }),
    );

    jobCenter.upsert({
      id: 99,
      repo: null,
      root: "D:/Work/boat",
      kind: "clone",
      title: "Clone boat",
      background: false,
      cancellable: true,
      state: "running",
      waiting: null,
      steps: [],
      progress: {
        phase: "Downloading LFS files",
        percent: 50,
        done: 1,
        total: 2,
        bytes: { done: 2_097_152, total: 4_194_304, perSec: 0, etaSecs: null },
        cancellable: true,
      },
      error: null,
      queuedAt: 0,
      startedAt: 0,
      endedAt: null,
    });
    expect(await screen.findByRole("status", { name: "Clone progress" })).toHaveTextContent(
      "Cloning · Downloading LFS files · 2.0 MB / 4.0 MB · 1 / 2 files",
    );

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(oncancel).toHaveBeenCalled();
    expect(calls.some((c) => c.cmd === "cancel_clone")).toBe(false);

    await fireEvent.click(screen.getByRole("button", { name: "Cancel clone" }));
    await vi.waitFor(() => expect(cloneTask.running).toBeNull());
    expect(calls.some((c) => c.cmd === "cancel_clone")).toBe(true);
  });

  it("turns a pasted `git clone` command into its URL and clones that", async () => {
    const calls = mockCommands({
      "plugin:dialog|open": () => "D:/VEX/3d-parts",
      clone_repo: () => "D:/VEX/3d-parts",
      remote_repos: signedOut,
    });
    render(CloneDialog, { onstart: (r: CloneRequest) => void cloneTask.run(r), oncancel: vi.fn() });

    const field = screen.getByLabelText("Repository URL");
    await fireEvent.input(field, { target: { value: "git clone https://me@bitbucket.org/team/3d-parts.git" } });
    expect(field).toHaveValue("https://me@bitbucket.org/team/3d-parts.git");

    await fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    await vi.waitFor(() => expect(screen.getByLabelText("Destination folder")).toHaveValue("D:/VEX/3d-parts"));
    await fireEvent.click(screen.getByRole("button", { name: /^Clone/ }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "clone_repo")?.args).toMatchObject({
        url: "https://me@bitbucket.org/team/3d-parts.git",
      }),
    );
  });

  it("clones into the chosen folder itself unless told to make a subfolder named after the repo", async () => {
    mockCommands({ "plugin:dialog|open": () => "D:\\VEX\\3d-parts\\", remote_repos: signedOut });
    render(CloneDialog, { onstart: vi.fn(), oncancel: vi.fn() });
    const dest = screen.getByLabelText("Destination folder");
    const into = screen.getByRole("checkbox", { name: /chosen folder itself/ });
    expect(into).toBeChecked();

    await fireEvent.input(screen.getByLabelText("Repository URL"), {
      target: { value: "https://me@bitbucket.org/team/3d-parts.git" },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    await vi.waitFor(() => expect(dest).toHaveValue("D:\\VEX\\3d-parts"));

    await fireEvent.click(into);
    expect(dest).toHaveValue("D:\\VEX\\3d-parts\\3d-parts");
    await fireEvent.input(screen.getByLabelText("Repository URL"), {
      target: { value: "https://me@bitbucket.org/team/boat.git" },
    });
    expect(dest).toHaveValue("D:\\VEX\\3d-parts\\boat");
    await fireEvent.click(into);
    expect(dest).toHaveValue("D:\\VEX\\3d-parts");
  });

  it("lists the saved logins' repos, searches them from the URL field, and signs in on request", async () => {
    const calls = mockCommands({
      remote_repos: ({ host, login }) =>
        host === "bitbucket"
          ? listed("bitbucket", ["j2studio/3d-parts", "j2studio/playfield"])
          : login === "saved"
            ? signedOut({ host })
            : listed("github", ["me/boat"]),
    });
    render(CloneDialog, { onstart: (r: CloneRequest) => void cloneTask.run(r), oncancel: vi.fn() });

    const list = await screen.findByRole("list", { name: "Your repositories" });
    expect(list).toHaveTextContent("3d-parts");
    expect(calls.filter((c) => c.cmd === "remote_repos").map((c) => c.args)).toEqual([
      { host: "github", login: "saved" },
      { host: "bitbucket", login: "saved" },
    ]);

    const field = screen.getByLabelText("Repository URL");
    await fireEvent.input(field, { target: { value: "play" } });
    expect(screen.getAllByRole("listitem").map((r) => r.textContent)).toEqual([expect.stringContaining("playfield")]);
    await fireEvent.click(screen.getByRole("button", { name: /playfield/ }));
    expect(field).toHaveValue("https://me@bitbucket.org/j2studio/playfield.git");
    expect(screen.getAllByRole("listitem")).toHaveLength(2);

    await fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
    await vi.waitFor(() => expect(list).toHaveTextContent("me/boat"));
    expect(calls.at(-1)?.args).toEqual({ host: "github", login: "ask" });
  });
});
