<script lang="ts">
  import type { Branch, Head } from "$lib/api";
  import { plural } from "$lib/text";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    head,
    current = null,
    hasRemote = false,
    canPush = false,
    canPull = false,
    lastAction = null,
    undoable = true,
    onpush,
    onpull,
    onamend,
  }: {
    head: Head;
    /** The checked-out branch, once the branches are read. */
    current?: Branch | null;
    hasRemote?: boolean;
    canPush?: boolean;
    canPull?: boolean;
    lastAction?: string | null;
    /** Ctrl+Z would undo it. */
    undoable?: boolean;
    onpush?: () => void;
    onpull?: () => void;
    onamend: () => void;
  } = $props();

  const upstream = $derived(current?.upstream ?? null);
  const ahead = $derived(upstream ? (current?.ahead ?? 0) : 0);
  const behind = $derived(upstream ? (current?.behind ?? 0) : 0);
  const publish = $derived(!!current && !upstream && hasRemote);

  const line = $derived.by(() => {
    if (head.kind === "unborn") {
      return "Add files to its folder and they show up here, ready for the first commit.";
    }
    if (!current) {
      return null;
    }
    const remote = upstream?.split("/")[0];
    if (ahead && behind) {
      return `${current.name} has ${plural(ahead, "commit")} ${remote} doesn't have, and ${remote} has ${behind} you don't.`;
    }
    if (ahead) {
      return `${current.name} has ${plural(ahead, "commit")} ${remote} doesn't have yet.`;
    }
    if (behind) {
      return `${upstream} has ${plural(behind, "commit")} you don't have yet.`;
    }
    return upstream ? `${current.name} is up to date with ${upstream}.` : hasRemote ? `${current.name} is only on this PC so far.` : null;
  });
</script>

<div class="clean"><div class="in">
  <b>{head.kind === "unborn" ? "No commits yet" : "All committed"}</b>
  {#if line}<p>{line}</p>{/if}
  {#if head.kind !== "unborn" && (ahead || behind || publish)}
    <div class="acts">
      {#if behind}
        <button type="button" class="pri" disabled={!canPull} onclick={onpull}><span class="run">Pull <span class="ab"><Icon name="kDown" />{behind}</span></span></button>
      {:else if publish}
        <button type="button" class="pri" disabled={!canPush} onclick={onpush}>Publish…</button>
      {:else}
        <button type="button" class="pri" disabled={!canPush} onclick={onpush}><span class="run">Push <span class="ab"><Icon name="kUp" />{ahead}</span></span></button>
      {/if}
      {#if ahead || publish}
        <button type="button" onclick={onamend}>Amend last commit</button>
      {/if}
    </div>
  {/if}
  {#if lastAction}<span class="ab last">Last action: {lastAction}{undoable ? " · Ctrl+Z undoes it" : ""}</span>{/if}
</div></div>

<style>
  .clean {
    flex: 1;
    min-height: 0;
    container-type: size;
  }
  .in {
    height: 100%;
    box-sizing: border-box;
    overflow: auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: safe center;
    gap: 8px;
    padding: 12px;
    text-align: center;
  }
  @container (max-height: 150px) {
    .in {
      gap: 4px;
      padding: 4px 10px;
    }
    .last {
      display: none;
    }
  }
  b {
    font-size: 14px;
    font-weight: 600;
  }
  p {
    margin: 0;
    color: var(--muted);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
  }
  .pri .ab {
    color: inherit;
    font-weight: 700;
  }
</style>
