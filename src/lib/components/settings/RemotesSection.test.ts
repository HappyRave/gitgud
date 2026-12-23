import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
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
      remote_mutate: ({ op }) => {
        if (op.kind === "setUrl") return [{ ...ssh, url: op.url }];
        if (op.kind === "rename") return [{ ...ssh, name: op.to }];
        if (op.kind === "add") return [{ ...ssh, name: op.name, url: op.url }];
        return [];
      },
    });
    render(RemotesSection, { repoId: 7, onerror: (m: string | null) => m && expect.fail(m) });

    await fireEvent.click(await screen.findByRole("button", { name: "Switch to SSH" }));
    expect(await screen.findByRole("button", { name: "Switch to HTTPS" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "remote_mutate")?.args).toEqual({
      id: 7,
      op: { kind: "setUrl", name: "origin", url: "git@bitbucket.org:studio/boat.git", push: false },
    });

    await fireEvent.input(screen.getByLabelText("Name of origin"), { target: { value: "bb" } });
    expect(screen.queryByRole("button", { name: /Switch to/ })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByLabelText("Name of bb")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "remote_mutate" && (c.args as { op: { kind: string } }).op.kind === "setUrl")).toHaveLength(1);

    await fireEvent.click(screen.getByRole("button", { name: "Remove…" }));
    await fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("No remotes yet.")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "remote_mutate").at(-1)?.args).toEqual({ id: 7, op: { kind: "remove", name: "bb" } });

    await fireEvent.input(screen.getByLabelText("New remote name"), { target: { value: "origin" } });
    await fireEvent.input(screen.getByLabelText("New remote URL"), { target: { value: "git@github.com:max/boat.git" } });
    await fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
    expect(await screen.findByLabelText("Name of origin")).toBeInTheDocument();
  });

  it("keeps what is typed for one remote while another is saved", async () => {
    let list = [https, { ...ssh, name: "fork" }];
    mockCommands({
      remote_list: () => list,
      remote_mutate: ({ op }) => {
        if (op.kind === "setUrl") {
          list = list.map((r) => (r.name === op.name ? { ...r, url: op.url } : r));
        }
        return list;
      },
    });
    render(RemotesSection, { repoId: 7, onerror: (m: string | null) => m && expect.fail(m) });
    await fireEvent.input(await screen.findByLabelText("Name of fork"), { target: { value: "mine" } });
    await fireEvent.input(screen.getByLabelText("URL of origin"), { target: { value: "https://example.com/boat.git" } });
    await fireEvent.click(screen.getAllByRole("button", { name: "Save" })[0]);
    await vi.waitFor(() => expect(screen.getAllByRole("button", { name: "Save" })).toHaveLength(1));
    expect(screen.getByLabelText("Name of fork")).toHaveValue("mine");
    expect(screen.getByLabelText("URL of origin")).toHaveValue("https://example.com/boat.git");
  });
});
