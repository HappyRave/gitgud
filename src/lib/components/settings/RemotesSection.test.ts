import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import type { RemoteInfo } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import RemotesSection from "./RemotesSection.svelte";

const https: RemoteInfo = {
  name: "origin",
  url: "https://max@bitbucket.org/studio/boat.git",
  pushUrl: null,
  transport: "https",
  swapped: "git@bitbucket.org:studio/boat.git",
  web: "https://bitbucket.org/studio/boat",
};
const ssh: RemoteInfo = { ...https, url: https.swapped!, transport: "ssh", swapped: "https://bitbucket.org/studio/boat.git" };

describe("RemotesSection", () => {
  it("switches a remote to SSH, edits, renames and removes it", async () => {
    const calls = mockCommands({
      remote_list: () => [https],
      remote_set_url: ({ url }) => [{ ...ssh, url }],
      remote_rename: ({ to }) => [{ ...ssh, name: to }],
      remote_remove: () => [],
      remote_add: ({ name, url }) => [{ ...ssh, name, url }],
    });
    render(RemotesSection, { repoId: 7, onerror: (m: string | null) => m && expect.fail(m) });

    await fireEvent.click(await screen.findByRole("button", { name: "Switch to SSH" }));
    expect(await screen.findByRole("button", { name: "Switch to HTTPS" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "remote_set_url")?.args).toEqual({
      id: 7,
      name: "origin",
      url: "git@bitbucket.org:studio/boat.git",
      push: false,
    });

    await fireEvent.input(screen.getByLabelText("Name of origin"), { target: { value: "bb" } });
    expect(screen.queryByRole("button", { name: /Switch to/ })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByLabelText("Name of bb")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "remote_set_url")).toHaveLength(1);

    await fireEvent.click(screen.getByRole("button", { name: "Remove…" }));
    await fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("No remotes yet.")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "remote_remove")?.args).toEqual({ id: 7, name: "bb" });

    await fireEvent.input(screen.getByLabelText("New remote name"), { target: { value: "origin" } });
    await fireEvent.input(screen.getByLabelText("New remote URL"), { target: { value: "git@github.com:max/boat.git" } });
    await fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
    expect(await screen.findByLabelText("Name of origin")).toBeInTheDocument();
  });
});
