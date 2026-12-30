<script lang="ts">
  import type { Snippet } from "svelte";

  type Side = { path?: string } | null;
  let props: { path?: string; before?: Side; after?: Side; lead?: Snippet; chrome?: Snippet; opener?: unknown } & Record<string, unknown> = $props();
  const sides = $derived([props.before?.path, props.after?.path].filter(Boolean).join(" "));
</script>

<div data-testid="stub" data-path={props.path} data-sides={sides} data-built={props.opener ? "yes" : "no"}>
  {@render props.lead?.()}
  {#if props.chrome}{@render props.chrome()}{/if}
</div>
