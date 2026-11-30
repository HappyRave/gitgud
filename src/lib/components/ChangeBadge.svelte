<script lang="ts">
  /** A, M, D, T as git marks changes; ? for untracked, ! for a conflict. */
  let { letter }: { letter: string } = $props();

  const tone = $derived(letter === "A" ? "add" : letter === "D" || letter === "!" ? "del" : letter === "?" ? "new" : "mod");
</script>

<span class="badge {tone}">{letter}</span>

<style>
  .badge {
    font: 600 10.5px var(--mono);
    width: 14px;
    text-align: center;
    flex: none;
  }
  .mod {
    color: var(--l4);
  }
  .add {
    color: var(--l2);
  }
  .del {
    color: var(--bad-ink);
  }
  .new {
    color: var(--muted);
  }
</style>
