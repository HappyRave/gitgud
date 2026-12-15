import { describe, expect, it } from "vitest";
import { blockingFiles, explainError } from "./errors";

describe("explainError", () => {
  it("explains common git errors with plain words and actionable fixes", () => {
    const pushRejected = explainError("! [rejected] main -> main (non-fast-forward)\nhint: Updates were rejected because the tip of your current branch is behind");
    expect(pushRejected.title).toContain("newer commits");
    expect(pushRejected.fix?.id).toBe("pull");

    const identity = explainError("fatal: unable to auto-detect email address\nAuthor identity unknown");
    expect(identity.title).toContain("identity");
    expect(identity.fix?.id).toBe("settings");

    const dirty = explainError("error: Your local changes to the following files would be overwritten by checkout:");
    expect(dirty.fix?.id).toBe("stash");

    const lfs = explainError("Error downloading object: Assets/Art/Tex.psd (LFS: smudge error)");
    expect(lfs.concept).toBe("Git LFS");
    expect(lfs.fix?.id).toBe("settings");
  });

  it("reads which files stand in the way of a switch", () => {
    const edits = "error: Your local changes to the following files would be overwritten by checkout:\n\tAssets/A b.cs\n\tREADME.md\nPlease commit your changes or stash them before you switch branches.\nAborting";
    expect(blockingFiles(edits)).toEqual({ files: ["Assets/A b.cs", "README.md"], untracked: false });
    const added = "error: The following untracked working tree files would be overwritten by checkout:\n\tnew.txt\nPlease move or remove them before you switch branches.\nAborting";
    expect(blockingFiles(added)).toEqual({ files: ["new.txt"], untracked: true });
    expect(blockingFiles("error: Your local changes to the following files would be overwritten by merge:\n\ta.txt\n")).toBeNull();
  });

  it("tells a file that is gone from a commit git doesn't know: fetching only helps the second", () => {
    const file = explainError("error: pathspec 'Assets/Old.prefab' did not match any file(s) known to git");
    expect(file.title).toContain("file");
    expect(file.fix).toBeUndefined();
    expect(explainError("fatal: bad revision 'feature/x'").fix?.id).toBe("fetch");
  });

  it.each([
    ["fatal: unable to access 'https://max@bitbucket.org/team/boat.git/': Could not resolve host: bitbucket.org", "Can't reach bitbucket.org"],
    ["fatal: unable to access 'https://max@git.work.example/boat.git/': The requested URL returned error: 503", "Can't reach git.work.example"],
    ["ssh: connect to host github.com port 22: Connection timed out", "Can't reach github.com"],
    ["fatal: Connection timed out", "Can't reach the remote"],
  ])("names the host it couldn't reach, for %j", (raw, title) => {
    expect(explainError(raw)).toMatchObject({ title, fix: { id: "retry" } });
  });

  it("falls back cleanly while keeping raw message intact", () => {
    const unknown = explainError("something unexpected happened\nsecond line");
    expect(unknown.title).toBe("Action failed");
    expect(unknown.explanation).toBe("something unexpected happened");
    expect(unknown.raw).toContain("something unexpected happened");
  });
});
