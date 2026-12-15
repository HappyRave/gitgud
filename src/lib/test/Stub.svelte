<script lang="ts">
  import type { Snippet } from "svelte";

  let props: { path?: string; lead?: Snippet; chrome?: Snippet; opener?: unknown } & Record<string, unknown> = $props();
</script>

<div data-testid="stub" data-path={props.path} data-built={props.opener ? "yes" : "no"}>
  {@render props.lead?.()}
  {#if props.chrome}{@render props.chrome()}{/if}
</div>
