import { describe, expect, it } from "vitest";
import type { SshKey } from "$lib/api";
import { addKeyPage, freeKeyName, hostLabel, usableKeys } from "./ssh";

const key = (name: string, passphrase = false, loaded = false): SshKey => ({
  name,
  path: `C:/Users/max/.ssh/${name}`,
  kind: "ED25519",
  bits: 256,
  fingerprint: `SHA256:${name}`,
  comment: "",
  passphrase,
  loaded,
  publicKey: "ssh-ed25519 AAAA",
});

describe("ssh helpers", () => {
  it("names hosts like a terminal", () => {
    expect(hostLabel({ user: null, host: "github.com", port: null })).toBe("git@github.com");
    expect(hostLabel({ user: "me", host: "h.local", port: 2222 })).toBe("me@h.local:2222");
  });

  it("picks a free key name", () => {
    expect(freeKeyName([])).toBe("id_ed25519");
    expect(freeKeyName([key("ID_ED25519"), key("id_ed25519_2")])).toBe("id_ed25519_3");
  });

  it("leaves out encrypted keys the agent doesn't hold", () => {
    const names = usableKeys([key("plain"), key("locked", true), key("agent", true, true)]).map((k) => k.name);
    expect(names).toEqual(["plain", "agent"]);
  });

  it("knows where to add a key", () => {
    expect(addKeyPage("ssh.bitbucket.org")).toContain("bitbucket.org/account");
    expect(addKeyPage("GitHub.com")).toContain("github.com/settings/ssh");
    expect(addKeyPage("git.studio.local")).toBeNull();
  });
});
