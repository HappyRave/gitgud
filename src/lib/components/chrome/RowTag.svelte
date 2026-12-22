<script lang="ts">
  /** A tag beside a file or folder name (+meta, LFS, line endings), centred in the row. */
  let { text, title, warn = false }: { text: string; title: string; warn?: boolean } = $props();
</script>

<span class="tag" class:warn {title}>{text}</span>

<style>
  .tag {
    flex: none;
    display: inline-flex;
    align-items: center;
    height: 12px;
    font: 600 9.5px/8px var(--mono);
    padding: 0 4px;
    border-radius: 3px;
    background: var(--hover);
    color: var(--muted);
  }
  .tag.warn {
    font-weight: 500;
    background: var(--warn);
    color: var(--warn-ink);
  }
</style>
