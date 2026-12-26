<script lang="ts">
  import type { CaptionPart } from "$lib/viewers/caption";

  let {
    parts,
    lead = true,
  }: {
    parts: CaptionPart[];
    /** The first part stands out. */
    lead?: boolean;
  } = $props();

  const ink = (p: CaptionPart) => (p.tone || p.changed ? `d-${p.tone || "mod"}` : undefined);
</script>

{#each parts as p, i (i)}
  {#if i > 0}<span>·</span>{/if}
  {#if i === 0 && lead}<b>{p.text}</b>{:else}<span class={ink(p)}>{p.text}</span>{/if}
{/each}
