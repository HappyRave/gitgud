import { describe, expect, it } from "vitest";
import { explainError } from "./errors";
import { Failure, type FailureKind } from "./failure";

const explain = (kind: FailureKind, message = "git's words") => explainError(new Failure(message, kind));

describe("explainError", () => {
  it("explains a known kind in plain words, whatever git said, with its fix", () => {
    expect(explain("remoteAhead")).toMatchObject({ title: "Remote has newer commits", fix: { id: "pull" } });
    expect(explain("noIdentity").fix?.id).toBe("settings");
    expect(explain("editsInTheWay").fix?.id).toBe("stash");
    expect(explain("lfs")).toMatchObject({ concept: "Git LFS", fix: { id: "settings" } });
  });

  it("tells a file that is gone from a commit git doesn't know: fetching only helps the second", () => {
    expect(explain("fileGone").title).toBe("File not found");
    expect(explain("fileGone").fix).toBeUndefined();
    expect(explain("unknownRevision").fix?.id).toBe("fetch");
  });

  it("names the host it couldn't reach, when git did", () => {
    expect(explainError(new Failure("x", "unreachable", { host: "bitbucket.org" }))).toMatchObject({
      title: "Can't reach bitbucket.org",
      fix: { id: "retry" },
    });
    expect(explain("unreachable").title).toBe("Can't reach the remote");
  });

  it("shows the first line of any other error", () => {
    expect(explain("other", "something unexpected happened\nsecond line")).toEqual({
      title: "Action failed",
      explanation: "something unexpected happened",
    });
    expect(explain("other", "x".repeat(300)).explanation).toHaveLength(178);
  });
});
