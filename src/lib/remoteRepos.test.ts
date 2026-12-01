import { describe, expect, it } from "vitest";
import type { HostRepos } from "$lib/api";
import { epoch, isQuery, matching } from "./remoteRepos";

const repo = (fullName: string, updated: string, description = "") => ({
  fullName,
  httpsUrl: `https://x/${fullName}.git`,
  sshUrl: `git@x:${fullName}.git`,
  description,
  private: true,
  updated,
});

const hosts: HostRepos[] = [
  {
    host: "github",
    access: "listed",
    account: "me",
    repos: [repo("me/boat", "2026-02-01T00:00:00Z", "Sailing game")],
  },
  {
    host: "bitbucket",
    access: "listed",
    account: "me-j2",
    repos: [repo("j2studio/3d-parts", "2026-03-01T00:00:00+00:00"), repo("j2studio/playfield", "2026-01-01T00:00:00+00:00")],
  },
  { host: "github", access: "signedOut", account: null, repos: [] },
];

describe("remote repo search", () => {
  it("tells a search from a URL or a path", () => {
    expect(isQuery("3d parts")).toBe(true);
    expect(isQuery("j2studio/play")).toBe(true);
    for (const url of ["https://github.com/a/b", "git@github.com:a/b.git", "ssh://git@x/a", "D:\\repos\\a", "./a", ""]) {
      expect(isQuery(url)).toBe(false);
    }
  });

  it("lists every host's repos newest first and filters by each word", () => {
    expect(matching(hosts, "").map((r) => r.fullName)).toEqual(["j2studio/3d-parts", "me/boat", "j2studio/playfield"]);
    expect(matching(hosts, "j2 PLAY").map((r) => r.fullName)).toEqual(["j2studio/playfield"]);
    expect(matching(hosts, "sailing")[0]).toMatchObject({ fullName: "me/boat", host: "github" });
    expect(matching(hosts, "https://github.com/me/boat.git")).toHaveLength(3);
  });

  it("reads ISO dates", () => {
    expect(epoch("1970-01-01T00:01:00Z")).toBe(60);
    expect(epoch("")).toBe(0);
  });
});
