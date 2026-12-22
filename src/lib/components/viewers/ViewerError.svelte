<script lang="ts">
  import type { Failure } from "$lib/failure";

  let {
    message,
    className = "state err",
  }: {
    message: Failure | string;
    className?: string;
  } = $props();
</script>

<p class={className} role="alert">{message}</p>

<style>
  .err {
    color: var(--bad-ink);
  }
</style>
