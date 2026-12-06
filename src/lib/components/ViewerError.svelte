<script lang="ts">
  let {
    message,
    className = "state err",
  }: {
    message: string;
    className?: string;
  } = $props();
</script>

<p class={className} role="alert">{message}</p>

<style>
  .err {
    color: var(--bad-ink);
  }
</style>
