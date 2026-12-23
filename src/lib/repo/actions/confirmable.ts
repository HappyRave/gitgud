import type { Opened } from "$lib/api";
import { Failure, failure } from "$lib/failure";
import type { RepoSession } from "../session.svelte";

/** A write that may need a yes: why it failed, or null. One to confirm (`undoesCommits`) isn't shown as an error. */
export async function confirmable(
  session: RepoSession,
  run: (id: number) => Promise<Opened>,
  done: string | undefined,
  label: string,
): Promise<Failure | null> {
  let reason = new Failure(`${label} didn't run`);
  const ok = await session.write(
    async (id) => {
      try {
        return await run(id);
      } catch (err) {
        reason = failure(err);
        throw reason;
      }
    },
    done,
    label,
  );
  if (ok) {
    return null;
  }
  if (reason.kind === "undoesCommits" && session.error === reason) {
    session.error = null;
  }
  return reason;
}
