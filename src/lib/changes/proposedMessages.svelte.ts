import { draftOf, keepDraft } from "./commitMessages";
import { joinMessage, splitMessage } from "./commitText";

export interface ProposedMessage {
  /** The proposal it came with. */
  proposal: string;
  /** What the approval is called in the op log. */
  action: string;
  text: string;
  /** When it was approved, in seconds. */
  time: number;
  /** It went into the commit box. */
  used: boolean;
  /** Its approval was undone. */
  undone: boolean;
}

/** The messages of the proposals staged since the last commit, for the commit box. */
export class ProposedMessages {
  #all = $state<ProposedMessage[]>([]);

  /** The last one approved and not undone. */
  readonly latest = $derived(this.#all.findLast((m) => !m.undone) ?? null);
  /** The texts of those undone since, which no message should keep. */
  readonly undone = $derived(this.#all.filter((m) => m.undone && m.text !== this.latest?.text).map((m) => m.text));

  add(proposal: { id: string; shortCommit: string }, message: string) {
    const text = joinMessage(splitMessage(message));
    const action = `Approve proposal ${proposal.shortCommit}`;
    this.#all = [
      ...this.#all.filter((m) => m.proposal !== proposal.id),
      { proposal: proposal.id, action, text, time: Date.now() / 1000, used: false, undone: false },
    ];
  }

  /** Takes back the messages whose approval was undone, and the draft in `repoId` when it is one of them. */
  undo(repoId: number, was: (message: ProposedMessage) => boolean) {
    for (const message of this.#all) {
      message.undone ||= was(message);
    }
    if (this.undone.includes(draftOf(repoId))) {
      keepDraft(repoId, "");
    }
  }

  /** Offers the message of a redone approval again. */
  redo(action: string, proposalId?: string | null) {
    const message = this.#all.find((m) => m.undone && (proposalId ? m.proposal === proposalId : m.action === action));
    if (message) {
      message.undone = false;
      message.used = false;
    }
  }

  /** Forgets them all, once committed. */
  clear() {
    this.#all = [];
  }
}
