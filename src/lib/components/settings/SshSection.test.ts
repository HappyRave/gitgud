import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import type { SshKey, SshOverview } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import SshSection from "./SshSection.svelte";

const key = (name: string, passphrase = false): SshKey => ({
  name,
  path: `C:/Users/max/.ssh/${name}`,
  kind: "ED25519",
  bits: 256,
  fingerprint: `SHA256:${name}`,
  comment: "max@studio",
  passphrase,
  loaded: false,
  publicKey: `ssh-ed25519 AAAA ${name}`,
});

const overview = (offered: string[]): SshOverview => ({
  client: "C:/Program Files/Git/usr/bin/ssh.exe",
  version: "OpenSSH_10.6p1",
  dir: "C:/Users/max/.ssh",
  agent: false,
  keys: [key("bb_work"), key("gh_old"), key("locked", true)],
  hosts: [
    {
      target: { user: "git", host: "ssh.bitbucket.org", port: null },
      remotes: ["origin"],
      keys: offered,
      configured: offered.length > 0,
      known: true,
    },
  ],
});

describe("SshSection", () => {
  it("finds the key a host accepts and points the host at it", async () => {
    let offered: string[] = [];
    const calls = mockCommands({
      ssh_overview: () => overview(offered),
      config_get_identity: () => ({ userName: "Max", userEmail: "max@studio" }),
      ssh_test: ({ key }) =>
        key === "bb_work" || (key === null && offered.length > 0)
          ? { ok: true, unknownHost: false, message: "authenticated via ssh key." }
          : { ok: false, unknownHost: false, message: "git@ssh.bitbucket.org: Permission denied (publickey)." },
      ssh_configure: ({ op }) => {
        if (op.kind === "useKey") {
          offered = [op.key];
        }
        return null;
      },
    });
    render(SshSection, { activeRepoId: 1, onerror: (m: string | null) => m && expect.fail(m) });

    expect(await screen.findByText(/Offers no key/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Test" }));
    expect(await screen.findByText(/Permission denied/)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Try each key" }));
    await fireEvent.click(await screen.findByRole("button", { name: "Use for ssh.bitbucket.org" }));

    expect(await screen.findByText("authenticated via ssh key.")).toBeInTheDocument();
    expect(screen.getByText(/Offers bb_work/)).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "ssh_test").map((c) => (c.args as { key: string | null }).key)).toEqual([null, "bb_work", "gh_old", null]);
    expect(calls.find((c) => c.cmd === "ssh_configure")?.args).toEqual({ op: { kind: "useKey", host: "ssh.bitbucket.org", key: "bb_work" } });
  });

  it("shows a new host's fingerprints before trusting it", async () => {
    const calls = mockCommands({
      ssh_overview: () => overview(["bb_work"]),
      config_get_identity: () => ({ userName: null, userEmail: null }),
      ssh_test: () => ({ ok: false, unknownHost: true, message: "Host key verification failed." }),
      ssh_scan_host: () => [{ line: "ssh.bitbucket.org ssh-ed25519 AAAA", kind: "ED25519", fingerprint: "SHA256:host" }],
      ssh_configure: () => null,
    });
    render(SshSection, { activeRepoId: 1, onerror: (m: string | null) => m && expect.fail(m) });
    await fireEvent.click(await screen.findByRole("button", { name: "Test" }));
    await fireEvent.click(await screen.findByRole("button", { name: "Check host key…" }));
    expect(await screen.findByText("ED25519 SHA256:host")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Trust and add to known_hosts" }));
    await screen.findAllByText("Host key verification failed.");
    expect(calls.find((c) => c.cmd === "ssh_configure")?.args).toEqual({
      op: { kind: "trustHost", target: { user: "git", host: "ssh.bitbucket.org", port: null }, lines: ["ssh.bitbucket.org ssh-ed25519 AAAA"] },
    });
  });

  it("generates a key named after the free default, comment from the identity", async () => {
    const keys: SshKey[] = [];
    const calls = mockCommands({
      ssh_overview: () => ({ ...overview([]), hosts: [], keys: [...keys] }),
      config_get_identity: () => ({ userName: "Max", userEmail: "max@studio" }),
      ssh_generate: ({ name }) => {
        const k = key(name);
        keys.push(k);
        return k;
      },
    });
    render(SshSection, { activeRepoId: null, onerror: (m: string | null) => m && expect.fail(m) });
    const name = (await screen.findByLabelText("New key name")) as HTMLInputElement;
    const comment = screen.getByLabelText("New key comment") as HTMLInputElement;
    await waitFor(() => expect(name.placeholder).toBe("id_ed25519"));
    await waitFor(() => expect(comment.placeholder).toBe("max@studio"));
    expect(name.value).toBe("");
    expect(comment.value).toBe("");
    await fireEvent.click(screen.getByRole("button", { name: "Generate ed25519 key" }));
    expect(await screen.findByText("Paste the public key in your host's settings:", { exact: false })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "ssh_generate")?.args).toEqual({ name: "id_ed25519", comment: "max@studio" });
    await waitFor(() => expect(name.placeholder).toBe("id_ed25519_2"));
  });

  it("generates with typed name and comment over the defaults", async () => {
    const calls = mockCommands({
      ssh_overview: () => ({ ...overview([]), hosts: [], keys: [] }),
      config_get_identity: () => ({ userName: "Max", userEmail: "max@studio" }),
      ssh_generate: ({ name }) => key(name),
    });
    render(SshSection, { activeRepoId: null, onerror: (m: string | null) => m && expect.fail(m) });
    const name = (await screen.findByLabelText("New key name")) as HTMLInputElement;
    await waitFor(() => expect(name.placeholder).toBe("id_ed25519"));
    await fireEvent.input(name, { target: { value: "work" } });
    await fireEvent.input(screen.getByLabelText("New key comment"), { target: { value: "me@work" } });
    await fireEvent.click(screen.getByRole("button", { name: "Generate ed25519 key" }));
    await waitFor(() => expect(calls.find((c) => c.cmd === "ssh_generate")?.args).toEqual({ name: "work", comment: "me@work" }));
    await waitFor(() => expect(name.value).toBe(""));
  });
});
