import { spawnSync } from "node:child_process";
import { expect, it, vi } from "vitest";
import { runChecks } from "./sh.ts";

vi.mock("node:child_process", async (orig) => ({
  ...(await orig<typeof import("node:child_process")>()),
  spawnSync: vi.fn(() => ({ status: 0 })),
}));

it("the release checks run the frontend tests once and leave the coverage floor alone", () => {
  vi.spyOn(console, "log").mockImplementation(() => {});
  runChecks();
  const ran = vi.mocked(spawnSync).mock.calls.map(([cmd, args]) => [cmd, ...(args ?? [])].join(" "));
  const tests = ran.filter((c) => /vitest|coverage/.test(c));
  expect(tests).toHaveLength(1);
  expect(tests[0]).toContain("coverage --coverage.thresholds.autoUpdate=false");
});
