<script lang="ts">
  import { tick, untrack } from "svelte";
  import { headCommitMessage, type CommitOptions } from "$lib/api";
  import { draftOf, keepDraft, rememberSent, sentMessages } from "$lib/commitMessages";
  import { prefs } from "$lib/prefs.svelte";
  import Icon from "./Icon.svelte";
  import { LayoutMorph } from "$lib/layoutMorph";
  import { morphOnChange } from "$lib/morphOnChange.svelte";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { foldX } from "$lib/motion";
  import { windowSize } from "$lib/windowSize.svelte";

  let {
    repoId,
    root,
    staged,
    branch = "",
    busy = false,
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
    /** Resolves when the commit landed; rejects to keep the message. */
    oncommit: (message: string, options?: CommitOptions) => Promise<void>;
    /** Drafts a commit message from the staged diff. */
    ondraft?: () => Promise<string | null>;
  } = $props();

  let message = $state(untrack(() => draftOf(repoId)));
  $effect(() => {
    const typed = message;
    untrack(() => keepDraft(repoId, typed));
  });
  // Up / Down walk the sent messages like a terminal; -1 is the message being typed (`typedDraft`).
  let historyAt = -1;
  let typedDraft = "";
  let amend = $state(false);
  let signoff = $state(false);
  let noVerify = $state(false);
  let showOptions = $state(false);
  let drafting = $state(false);
  let box = $state<HTMLTextAreaElement | null>(null);
  let form = $state<HTMLFormElement | null>(null);
  let row = $state<HTMLDivElement | null>(null);

  // R14: a short window keeps the message on one line next to Commit until it is typed in. R15: the
  // message and the buttons glide between the two layouts, and the box's height eases.
  let typing = $state(false);
  const shortHold = new ReactiveHold(440, () => windowSize.height);
  const compact = $derived(shortHold.value && !typing);
  morphOnChange(
    new LayoutMorph({
      container: () => form,
      items: () => [box, row].filter((el): el is HTMLTextAreaElement | HTMLDivElement => !!el).map((el) => ({ el })),
      sizeContainer: true,
    }),
    () => compact,
  );

  /** Puts the cursor in the message (C in the working copy). */
  export function focus() {
    box?.focus();
  }
  const ready = $derived((staged > 0 || amend) && message.trim() !== "" && !busy);
  const hint = $derived(
    amend
      ? `Amending last commit${staged > 0 ? ` + ${staged} file${staged === 1 ? "" : "s"}` : ""}`
      : staged === 0
        ? "Stage files to commit them"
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

  async function toggleAmend(checked: boolean) {
    amend = checked;
    if (checked && repoId !== undefined && message.trim() === "") {
      try {
        const last = await headCommitMessage(repoId);
        // Unticked meanwhile: the old message would turn a new commit into a copy of the last.
        if (last && amend && message.trim() === "") {
          message = last;
        }
      } catch (err) {
        // Unborn or unreadable HEAD: the user types a message.
        console.error("last commit message:", err);
      }
    }
  }

  async function submit() {
    if (!ready) {
      return;
    }
    const hasOptions = amend || signoff || noVerify;
    try {
      if (hasOptions) {
        await oncommit(message, { amend, signoff, noVerify });
      } else {
        await oncommit(message);
      }
      rememberSent(message, root);
      message = "";
      historyAt = -1;
      amend = false;
      signoff = false;
      noVerify = false;
      showOptions = false;
    } catch {
      // The caller shows the error; the message stays for another try.
    }
  }

  async function runDraft() {
    if (!ondraft || busy || drafting || staged === 0) {
      return;
    }
    drafting = true;
    try {
      const drafted = await ondraft();
      if (drafted && drafted.trim() !== "") {
        message = drafted;
        box?.focus();
      }
    } finally {
      drafting = false;
    }
  }

  function onKey(event: KeyboardEvent) {
    if (event.key === "Enter" && event.ctrlKey) {
      event.preventDefault();
      submit();
    } else if (event.key === "Escape") {
      showOptions = false;
      box?.blur();
    } else if ((event.key === "ArrowUp" || event.key === "ArrowDown") && !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey) {
      recall(event, event.key === "ArrowUp" ? 1 : -1);
    }
  }

  /** Steps through sent messages once the caret can't move further up / down in the text. */
  async function recall(event: KeyboardEvent, by: 1 | -1) {
    if (box === null || box.selectionStart !== box.selectionEnd) {
      return;
    }
    const caret = box.selectionStart;
    const atEdge = by === 1 ? !message.slice(0, caret).includes("\n") : !message.slice(caret).includes("\n");
    if (!atEdge) {
      return;
    }
    const sent = sentMessages(prefs.commitHistory === "repo" ? root : null);
    const next = historyAt + by;
    if (next < -1 || next >= sent.length) {
      return;
    }
    event.preventDefault();
    if (historyAt === -1) {
      typedDraft = message;
    }
    historyAt = next;
    message = next === -1 ? typedDraft : sent[next];
    await tick();
    box?.setSelectionRange(message.length, message.length);
  }
</script>

<svelte:window
  onpointerdown={(e) => {
    if (showOptions && form && e.target instanceof Node && !form.contains(e.target)) {
      showOptions = false;
    }
  }}
/>

<form
  bind:this={form}
  class:compact
  aria-label="Commit"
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
  <textarea
    bind:this={box}
    bind:value={message}
    onkeydown={onKey}
    oninput={() => (historyAt = -1)}
    onfocus={() => (typing = true)}
    placeholder="Summary · what changed and why"
    aria-label="Commit message"
    rows="3"
  ></textarea>
  <div class="bt" bind:this={row}>
    {#if !compact}
      <span class="ab" transition:foldX>{hint}</span>
      {#if signoff}<span class="badge" transition:foldX>sign-off</span>{/if}
      {#if noVerify}<span class="badge warn" transition:foldX>no-verify</span>{/if}
    {/if}
    <span class="sp"></span>
    {#if ondraft}
      <button
        type="button"
        disabled={busy || drafting || staged === 0}
        title="Draft commit message from staged diff"
        onclick={runDraft}>{#if drafting}Drafting…{:else}<Icon name="sparkle" /> Draft{/if}</button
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

<style>
  form {
    position: relative;
    flex: none;
    box-sizing: border-box;
    height: var(--commit-h);
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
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
    z-index: 5;
    display: grid;
    gap: 5px;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--panel);
    border: 1px solid var(--line);
    box-shadow: 0 8px 22px color-mix(in srgb, #000 20%, transparent);
    font-size: 11.5px;
  }
  .opts label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  textarea {
    resize: none;
    min-height: 0;
    height: 100%;
    box-sizing: border-box;
  }
  .bt {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .sp {
    flex: 1;
  }
  form.compact {
    height: auto;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: auto;
  }
  form.compact textarea {
    height: 26px;
    overflow: hidden;
  }
  .ab,
  .badge {
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
