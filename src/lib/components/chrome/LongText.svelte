<script lang="ts" module>
  /** Longest line or value drawn whole: a minified file is one line of megabytes. */
  export const LONG_TEXT = 2000;
  /** Characters both versions share, kept before their first difference. */
  const CONTEXT = 100;
</script>

<script lang="ts">
  let {
    text,
    other = null,
  }: {
    text: string;
    /** The version it is compared with: a difference past the cut brings the text around it into view. */
    other?: string | null;
  } = $props();

  const start = $derived.by(() => {
    if (other === null || other === text || text.length <= LONG_TEXT) {
      return 0;
    }
    let same = 0;
    while (same < text.length && text[same] === other[same]) {
      same++;
    }
    return same < LONG_TEXT ? 0 : same - CONTEXT;
  });
  let from = $derived((void text, start));
  let shown = $derived((void text, LONG_TEXT));
  const hidden = $derived(text.length - from - shown);

  function run(event: MouseEvent, show: () => void) {
    event.stopPropagation();
    show();
  }

  /** The row it is in picks its line with Enter and Space; shortcuts still go through. */
  function onkeydown(event: KeyboardEvent) {
    if ((event.key === "Enter" || event.key === " ") && !event.ctrlKey) {
      event.stopPropagation();
    }
  }
</script>

{#snippet more(label: string, show: () => void)}<button
    type="button"
    class="link"
    onmousedown={(e) => e.preventDefault()}
    onclick={(e) => run(e, show)}
    {onkeydown}>{label}</button
  >{/snippet}

{#if from > 0}<span class="cut-off">[{from.toLocaleString("en-US")} same characters hidden] </span>{@render more("Show them", () => {
    shown += from;
    from = 0;
  })}{" "}{/if}{text.slice(from, from + shown)}{#if hidden > 0}<span class="cut-off"> … [{hidden.toLocaleString("en-US")} characters hidden] </span>{@render more(
    "Show more",
    () => (shown *= 10),
  )}{/if}

<style>
  .cut-off {
    color: var(--muted);
  }
  .link {
    text-align: left;
  }
</style>
