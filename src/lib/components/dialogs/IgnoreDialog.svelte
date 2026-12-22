<script lang="ts">
  import { onMount } from "svelte";
  import type { IgnoreScope } from "$lib/api";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    path,
    busy = false,
    onignore,
    oncancel,
  }: {
    path: string;
    busy?: boolean;
    onignore: (scope: IgnoreScope) => void;
    oncancel: () => void;
  } = $props();

  const cut = $derived(path.lastIndexOf("/"));
  const name = $derived(path.slice(cut + 1));
  const dot = $derived(name.lastIndexOf("."));
  const options = $derived<{ id: IgnoreScope; label: string; what: string }[]>([
    { id: "file", label: "Only this file", what: path },
    ...(cut > 0 ? [{ id: "folder" as const, label: "Everything in its folder", what: `${path.slice(0, cut)}/` }] : []),
    ...(dot >= 0 && dot < name.length - 1 ? [{ id: "extension" as const, label: "Every file of this type", what: `*${name.slice(dot)}` }] : []),
  ]);

  let scope = $state<IgnoreScope>("file");
  let goButton = $state<HTMLButtonElement | null>(null);
  onMount(() => goButton?.focus());
</script>

<Dialog title="Ignore {name}" width={440} hint="Undoable with Ctrl+Z" {oncancel} onsubmit={() => !busy && onignore(scope)}>
  {#each options as o (o.id)}
    <label class="opt" class:sel={scope === o.id}>
      <input type="radio" name="ignore-scope" value={o.id} bind:group={scope} />
      <div>
        <b>{o.label}</b>
        <span class="ab mono">{o.what}</span>
      </div>
    </label>
  {/each}
  <p class="ab">Goes into the repository's <code>.gitignore</code>, so it counts for everyone once committed.</p>
  {#snippet actions()}
    <button type="submit" class="pri" bind:this={goButton} disabled={busy}>
      <span class="run">Ignore <span class="k"><Icon name="kEnter" /></span></span>
    </button>
  {/snippet}
</Dialog>

<style>
  .ab.mono {
    overflow-wrap: anywhere;
  }
</style>
