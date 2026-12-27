<script lang="ts">
  /** A, M, D, R, T as git marks changes; ? for untracked, ! for a conflict. */
  let { letter }: { letter: string } = $props();

  const TONES: Record<string, string> = { A: "add", D: "del", "!": "del", "?": "new", R: "ren" };
  const tone = $derived(TONES[letter] ?? "mod");
</script>

<span class="badge {tone}">{letter}</span>

<style>
  .badge {
    font: 600 10.5px var(--mono);
    width: 14px;
    padding: 0;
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
  .ren {
    color: var(--l0);
  }
</style>
