<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { headCommitMessage, type CommitOptions, type Reversion } from "$lib/api";
  import { draftOf, keepDraft, rememberSent, sentMessages } from "$lib/changes/commitMessages";
  import { joinMessage, splitMessage, SUMMARY_MAX } from "$lib/changes/commitText";
  import { dismissOnOutside } from "$lib/dismiss";
  import { clampCommit, commitHeight } from "$lib/changes/inspector";
  import type { ProposedMessage, ProposedMessages } from "$lib/changes/proposedMessages.svelte";
  import { failure } from "$lib/failure";
  import { LayoutMorph } from "$lib/layoutMorph";
  import { morphOnChange } from "$lib/morphOnChange.svelte";
  import { prefs, setPaneSize } from "$lib/prefs.svelte";
  import { windowSize } from "$lib/windowSize.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";
  import UndoCommitsDialog from "$lib/components/dialogs/UndoCommitsDialog.svelte";

  let {
    repoId,
    root,
    staged,
    branch = "",
    busy = false,
    proposed,
    oncommit,
    ondraft,
  }: {
    repoId?: number;
    /** The repo's folder, which keys its sent messages. */
    root: string;
    /** Number of staged entries. */
    staged: number;
    /** Where the commit lands, for the hint line. */
    branch?: string;
    busy?: boolean;
    /** The messages of the proposals just staged. */
    proposed?: ProposedMessages;
    /** Resolves when the commit landed; rejects to keep the message. */
    oncommit: (message: string, options?: CommitOptions) => Promise<void>;
    /** Drafts a commit message from the staged diff. */
    ondraft?: () => Promise<string | null>;
  } = $props();

  // One text in two fields: the summary stays in view over the body, and the keys cross the line between them.
  let parts = $state(untrack(() => splitMessage(draftOf(repoId))));
  const message = $derived(joinMessage(parts));
  const setMessage = (text: string) => (parts = splitMessage(text));
  $effect(() => {
    const typed = message;
    untrack(() => keepDraft(repoId, typed));
  });
  const offered = $derived(staged > 0 ? (proposed?.latest ?? null) : null);
  $effect(() => {
    const offer = offered;
    const undone = proposed?.undone ?? [];
    untrack(() => {
      if (undone.includes(message)) {
        setMessage("");
      }
      if (offer && !offer.used && message.trim() === "") {
        useProposed(offer);
      }
    });
  });

  function useProposed(offer: ProposedMessage) {
    setMessage(offer.text);
    offer.used = true;
  }
  // Up / Down walk the sent messages like a terminal; -1 is the message being typed (`typedDraft`).
  let historyAt = -1;
  let typedDraft = "";
  let amend = $state(false);
  let signoff = $state(false);
  let noVerify = $state(false);
  let showOptions = $state(false);
  let drafting = $state(false);
  /** A draft that came back after the message was typed in: offered, not put over it. */
  let readyDraft = $state<string | null>(null);
  let box = $state<HTMLTextAreaElement | null>(null);
  let bodyBox = $state<HTMLTextAreaElement | null>(null);
  let text = $state<HTMLDivElement | null>(null);
  let form = $state<HTMLFormElement | null>(null);
  let row = $state<HTMLDivElement | null>(null);

  // R14: a short window keeps the message on one line next to Commit until it is typed in. R15: the
  // message and the buttons glide between the two layouts, and the box's height eases.
  let typing = $state(false);
  const compact = $derived(windowSize.height < 440 && !typing);
  morphOnChange(
    new LayoutMorph({
      container: () => form,
      items: () => [text, row].filter((el): el is HTMLDivElement => !!el).map((el) => ({ el })),
      sizeContainer: true,
    }),
    () => compact,
  );

  function resize(h: number) {
    setPaneSize("commitHeight", clampCommit(h, form?.parentElement?.clientHeight || 800));
  }

  /** Puts the cursor in the message (C in the working copy). */
  export function focus() {
    box?.focus();
  }

  /** Ticks Amend, the last commit's message filled in and the cursor in it. */
  export function amendLast() {
    toggleAmend(true);
    box?.focus();
  }
  const ready = $derived((staged > 0 || amend) && message.trim() !== "" && !busy);
  const hint = $derived(
    amend
      ? `Amending last commit${staged > 0 ? ` + ${staged} file${staged === 1 ? "" : "s"}` : ""}`
      : staged === 0
        ? "Stage files to commit them"
        : message.trim() === ""
          ? `Write a summary to commit ${staged} file${staged === 1 ? "" : "s"}`
          : `${staged} file${staged === 1 ? "" : "s"} staged${branch ? ` · on ${branch}` : ""}`,
  );
  const buttonLabel = $derived(
    amend
      ? staged > 0
        ? `Amend + ${staged} file${staged === 1 ? "" : "s"}`
        : "Amend last commit"
      : staged > 0
        ? `Commit ${staged} file${staged === 1 ? "" : "s"}`
        : "Commit",
  );

  /** What Amend filled in: taken back, unless edited, when it's unticked or the box closes. */
  let prefilled: string | null = null;
  /** The last commit when Amend was ticked. */
  let amended: string | undefined;

  function dropPrefill() {
    if (prefilled !== null && message === prefilled) {
      setMessage("");
      keepDraft(repoId, "");
    }
    prefilled = null;
  }
  onDestroy(dropPrefill);

  async function toggleAmend(checked: boolean) {
    amend = checked;
    amended = undefined;
    if (!checked) {
      dropPrefill();
      return;
    }
    if (repoId !== undefined) {
      try {
        const last = await headCommitMessage(repoId);
        // Unticked meanwhile: the old message would turn a new commit into a copy of the last.
        if (!last || !amend) {
          return;
        }
        amended = last.id;
        if (message.trim() === "") {
          setMessage(last.message);
          prefilled = message;
        }
      } catch (err) {
        // Unborn or unreadable HEAD: the user types a message.
        console.error("last commit message:", err);
      }
    }
  }

  /** The earlier commits this one would undo, until it's confirmed or cancelled. */
  let undoes = $state.raw<Reversion[]>([]);

  async function submit(undoCommits = false) {
    if (!ready) {
      return;
    }
    undoes = [];
    const hasOptions = amend || signoff || noVerify || undoCommits;
    const sent = message;
    try {
      if (hasOptions) {
        await oncommit(sent, { amend, expected: amended, signoff, noVerify, ...(undoCommits ? { undoCommits } : {}) });
      } else {
        await oncommit(sent);
      }
      rememberSent(sent, root);
      // Only what was sent is cleared: the next message may be under way, and the box may be gone,
      // its effect no longer saving the draft.
      if (draftOf(repoId) === sent) {
        keepDraft(repoId, "");
      }
      if (message === sent) {
        setMessage("");
      }
      prefilled = null;
      readyDraft = null;
      historyAt = -1;
      amend = false;
      amended = undefined;
      signoff = false;
      noVerify = false;
      showOptions = false;
    } catch (err) {
      // The caller shows any other error; the message stays for another try.
      const { kind, reversions } = failure(err);
      if (kind === "undoesCommits") {
        undoes = reversions;
      }
    }
  }

  function useDraft(drafted: string) {
    setMessage(drafted);
    readyDraft = null;
    box?.focus();
  }

  async function runDraft() {
    if (!ondraft || busy || drafting || staged === 0) {
      return;
    }
    drafting = true;
    const before = message;
    try {
      const drafted = await ondraft();
      if (!drafted?.trim()) {
        return;
      }
      if (message === before) {
        useDraft(drafted);
      } else {
        readyDraft = drafted;
      }
    } finally {
      drafting = false;
    }
  }

  function onKey(event: KeyboardEvent & { currentTarget: HTMLTextAreaElement }) {
    const field = event.currentTarget;
    if (event.isComposing) {
      return;
    }
    if (event.key === "Enter" && event.ctrlKey) {
      event.preventDefault();
      submit();
    } else if (event.key === "Escape") {
      field.blur();
    } else if (!event.ctrlKey && !event.altKey && !event.metaKey && field.selectionStart === field.selectionEnd) {
      const inSummary = field === box;
      const before = field.value.slice(0, field.selectionStart);
      const after = field.value.slice(field.selectionStart);
      if (event.key === "Enter" && inSummary) {
        parts = { ...parts, summary: before, body: after && parts.body ? `${after}\n${parts.body}` : after || parts.body };
        moveTo(event, "body", 0);
      } else if ((event.key === "Backspace" && !inSummary && !before) || (event.key === "Delete" && inSummary && !after && parts.body)) {
        const { summary, body } = splitMessage(parts.body);
        const at = parts.summary.length;
        parts = { ...parts, summary: parts.summary + summary, body };
        moveTo(event, "summary", at);
      } else if (event.key === "ArrowUp" && !event.shiftKey && !before.includes("\n")) {
        if (inSummary) {
          recall(event, 1);
        } else {
          moveTo(event, "summary", parts.summary.length);
        }
      } else if (event.key === "ArrowDown" && !event.shiftKey && !after.includes("\n")) {
        if (inSummary && parts.body) {
          moveTo(event, "body", 0);
        } else {
          recall(event, -1);
        }
      }
    }
  }

  /** Puts the caret in the other field, as one text would. */
  async function moveTo(event: Event, to: "summary" | "body", at: number) {
    event.preventDefault();
    await tick();
    const field = to === "summary" ? box : bodyBox;
    field?.focus();
    field?.setSelectionRange(at, at);
  }

  function onSummary(event: Event & { currentTarget: HTMLTextAreaElement }) {
    historyAt = -1;
    const field = event.currentTarget;
    if (!/[\r\n]/.test(field.value)) {
      parts.summary = field.value;
      return;
    }
    // Pasted lines: the first stays, the others go on top of the body.
    const { summary, gap, body } = splitMessage(field.value);
    parts = { summary, gap, body: body && parts.body ? `${body}\n${parts.body}` : body || parts.body };
    field.value = summary;
    moveTo(event, "body", body.length);
  }

  /** Steps through sent messages. */
  async function recall(event: KeyboardEvent, by: 1 | -1) {
    const sent = sentMessages(prefs.commitHistory === "repo" ? root : null);
    const next = historyAt + by;
    if (next < -1 || next >= sent.length) {
      return;
    }
    if (historyAt === -1) {
      typedDraft = message;
    }
    historyAt = next;
    setMessage(next === -1 ? typedDraft : sent[next]);
    if (parts.body) {
      await moveTo(event, "body", parts.body.length);
    } else {
      await moveTo(event, "summary", parts.summary.length);
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form
  bind:this={form}
  {@attach dismissOnOutside(() => (showOptions = false), { active: () => showOptions, escape: false })}
  class:compact
  style:--commit-h="{commitHeight()}px"
  aria-label="Commit"
  onkeydown={(e) => {
    if (e.key === "Escape" && showOptions) {
      e.preventDefault();
      e.stopPropagation();
      showOptions = false;
    }
  }}
  onfocusout={(e) => {
    if (!(e.relatedTarget instanceof Node && form?.contains(e.relatedTarget))) {
      typing = false;
    }
  }}
  onsubmit={(e) => {
    e.preventDefault();
    submit();
  }}
>
  <Splitter
    orientation="horizontal"
    label="Resize commit box"
    class="commit-split"
    measure={commitHeight}
    onmove={(from, d) => resize(from - d)}
    onreset={() => setPaneSize("commitHeight", null)}
  />
  {#if showOptions}
    <div class="opts" role="group" aria-label="Commit options">
      <label>
        <input type="checkbox" checked={amend} onchange={(e) => toggleAmend((e.currentTarget as HTMLInputElement).checked)} />
        Amend
      </label>
      <label>
        <input type="checkbox" bind:checked={signoff} />
        Sign-off <code>-s</code>
      </label>
      <label>
        <input type="checkbox" bind:checked={noVerify} />
        Skip hooks <code>--no-verify</code>
      </label>
    </div>
  {/if}
  <div class="text" bind:this={text}>
    <div class="summary">
      <div class="grow">
        <!-- Sizes the field to its text, and tints what's past the limit behind it. -->
        <div class="mirror" aria-hidden="true">{parts.summary.slice(0, SUMMARY_MAX)}<mark>{parts.summary.slice(SUMMARY_MAX)}</mark>&#8203;</div>
        <textarea
          bind:this={box}
          value={parts.summary}
          onkeydown={onKey}
          oninput={onSummary}
          onfocus={() => (typing = true)}
          placeholder="Summary · what changed and why"
          aria-label="Commit message"
          rows="1"
        ></textarea>
      </div>
      {#if parts.summary}
        <span class="count" class:over={parts.summary.length > SUMMARY_MAX} title="Hosts cut a summary after {SUMMARY_MAX} characters"
          >{parts.summary.length} / {SUMMARY_MAX}</span
        >
      {/if}
    </div>
    <textarea
      class="body"
      bind:this={bodyBox}
      bind:value={parts.body}
      onkeydown={onKey}
      oninput={() => (historyAt = -1)}
      onfocus={() => (typing = true)}
      placeholder="Details, if there's more to say"
      aria-label="Commit details"
    ></textarea>
  </div>
  <div class="bt" bind:this={row}>
    <span class="ab tuck" class:tucked={compact}>{hint}</span>
    {#if signoff}<span class="badge tuck" class:tucked={compact}>sign-off</span>{/if}
    {#if noVerify}<span class="badge warn tuck" class:tucked={compact}>no-verify</span>{/if}
    <span class="sp"></span>
    {#if offered && !offered.used}
      {@const offer = offered}
      <button
        type="button"
        title={`Replaces what you typed with:\n\n${offer.text}`}
        onclick={() => {
          useProposed(offer);
          box?.focus();
        }}><Icon name="sparkle" /> <span>Use the proposal's</span></button
      >
    {:else if readyDraft !== null}
      <button type="button" title={`Replaces what you typed with:\n\n${readyDraft}`} onclick={() => useDraft(readyDraft!)}
        ><Icon name="sparkle" /> <span>Use draft</span></button
      >
    {:else if ondraft}
      <button
        type="button"
        disabled={busy || drafting || staged === 0}
        title="Draft commit message from staged diff"
        onclick={runDraft}>{#if drafting}Drafting…{:else}<Icon name="sparkle" /> <span>Draft</span>{/if}</button
      >
    {/if}
    <button
      type="button"
      class:on={showOptions || amend || signoff || noVerify}
      aria-label="Commit options"
      aria-expanded={showOptions}
      title="Amend, sign-off, skip hooks"
      onclick={() => (showOptions = !showOptions)}
    ><Icon name="more" /></button>
    <button type="submit" class="pri" disabled={!ready} title="Ctrl+Enter">
      {buttonLabel}
    </button>
  </div>
</form>

{#if undoes.length}
  <UndoCommitsDialog reversions={undoes} {amend} {busy} onconfirm={() => submit(true)} oncancel={() => (undoes = [])} />
{/if}

<style>
  form {
    position: relative;
    flex: none;
    box-sizing: border-box;
    height: var(--commit-h);
    max-height: 50%;
    display: grid;
    grid-template: minmax(0, 1fr) auto / minmax(0, 1fr);
    gap: 6px;
    padding: 8px 10px;
    border-top: 1px solid var(--line);
    background: var(--panel);
  }
  /* A popover, so opening it moves nothing. */
  .opts {
    position: absolute;
    right: 10px;
    bottom: calc(100% + 4px);
    z-index: var(--z-local-pop);
    display: grid;
    gap: 5px;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--panel);
    border: 1px solid var(--line);
    box-shadow: var(--shadow-pop);
    font-size: 11.5px;
  }
  .opts label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  /* Over the form's top line, so it takes no height of its own. */
  form > :global(.commit-split) {
    position: absolute;
    inset: -3px 0 auto;
    z-index: 1;
  }
  .text {
    display: flex;
    flex-direction: column;
    min-height: 0;
    box-sizing: border-box;
    padding: 5px 8px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--bg);
  }
  .text:focus-within {
    border-color: var(--l0);
    background: var(--panel);
  }
  .text textarea,
  .mirror {
    display: block;
    width: 100%;
    margin: 0;
    padding: 0;
    border: 0;
    background: none;
    resize: none;
    box-sizing: border-box;
  }
  .summary {
    flex: none;
    display: flex;
    gap: 10px;
    padding-bottom: 4px;
    margin-bottom: 4px;
    border-bottom: 1px solid var(--line);
    font-weight: 600;
  }
  .grow {
    display: grid;
    min-width: 0;
    max-height: 4lh;
    overflow-y: auto;
  }
  .grow > * {
    grid-area: 1 / 1;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    overflow: hidden;
  }
  .mirror {
    color: transparent;
  }
  .mirror mark {
    color: transparent;
    background: var(--warn);
  }
  .count {
    flex: none;
    font: 11px var(--mono);
    line-height: 1lh;
    color: var(--muted);
  }
  .count.over {
    color: var(--warn-ink);
  }
  .body {
    flex: 1;
    min-height: 0;
  }
  .bt {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .ab,
  .badge {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .bt > .tuck {
    min-width: 0;
  }
  .bt > .tucked {
    margin-right: -6px;
  }
  form.compact {
    height: auto;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: auto;
  }
  form.compact > :global(.commit-split),
  form.compact .body,
  form.compact .bt > .sp {
    display: none;
  }
  form.compact .text {
    height: 26px;
    padding: 3px 8px;
    overflow: hidden;
  }
</style>
