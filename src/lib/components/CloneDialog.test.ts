import { fireEvent, render, screen } from "@testing-library/svelte";
import { emit } from "@tauri-apps/api/event";
import { describe, expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import type { HostRepos, RepoHost } from "$lib/api";
import CloneDialog from "./CloneDialog.svelte";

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
  it("submits URL/dest/longpaths, streams git + LFS progress, and calls cancel_clone on Cancel", async () => {
    let rejectClone!: (err: string) => void;
    const calls = mockCommands({
      "plugin:dialog|open": () => "D:/Work",
      clone_repo: () => new Promise((_, rej) => (rejectClone = rej)),
      cancel_clone: () => {
        rejectClone("cancelled");
        return true;
      },
      remote_repos: signedOut,
    });
    const oncloned = vi.fn();
    render(CloneDialog, { oncloned, oncancel: vi.fn() });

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

    await emit("clone-progress", {
      phase: "LFS download",
      percent: 50,
      done: 2_097_152,
      total: 4_194_304,
      lfs: {
        state: "download",
        filesDone: 1,
        filesTotal: 2,
        bytesDone: 2_097_152,
        bytesTotal: 4_194_304,
        currentFile: "tex.png",
      },
    });
    expect(await screen.findByRole("status", { name: "Clone progress" })).toHaveTextContent("LFS 1/2");

    await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "cancel_clone")).toBe(true));
  });

  it("turns a pasted `git clone` command into its URL and clones that", async () => {
    const calls = mockCommands({
      "plugin:dialog|open": () => "D:/VEX",
      clone_repo: () => "D:/VEX/3d-parts",
      remote_repos: signedOut,
    });
    render(CloneDialog, { oncloned: vi.fn(), oncancel: vi.fn() });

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

  it("lists the saved logins' repos, searches them from the URL field, and signs in on request", async () => {
    const calls = mockCommands({
      remote_repos: ({ host, login }) =>
        host === "bitbucket"
          ? listed("bitbucket", ["j2studio/3d-parts", "j2studio/playfield"])
          : login === "saved"
            ? signedOut({ host })
            : listed("github", ["me/boat"]),
    });
    render(CloneDialog, { oncloned: vi.fn(), oncancel: vi.fn() });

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
