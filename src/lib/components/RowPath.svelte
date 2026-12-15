<script lang="ts">
  import { markRuns } from "$lib/changes/filter";
  import { pathParts } from "$lib/graph/match";

  /** A file row's folder and name, with the filter's words or the history's find query marked. A tight row cuts the folder first. */
  let { dir, name, words, findQuery = null }: { dir: string; name: string; words: readonly string[]; findQuery?: string | null } = $props();

  type Part = { text: string; mark: boolean };
  const runs = (text: string): Part[] => markRuns(text, words).map((r) => ({ text: r.text, mark: r.hit }));
  const found = $derived(findQuery ? pathParts(dir + name, findQuery) : null);
  const inDir = $derived(found?.filter((p) => p.dir) ?? runs(dir));
  const inName = $derived(found?.filter((p) => !p.dir) ?? runs(name));
  /** The folder's last slash stays when the folder is cut. */
  const slash = $derived(dir ? inDir.at(-1) : undefined);
</script>

{#snippet part(text: string, mark: boolean)}{#if mark}<mark class:find={found}>{text}</mark>{:else}{text}{/if}{/snippet}

<span class="rp"
  >{#if slash}<span class="dir"
      >{#each inDir as p, i (i)}{@render part(p === slash ? p.text.slice(0, -1) : p.text, p.mark)}{/each}</span
    ><span class="slash">{@render part("/", slash.mark)}</span>{/if}<span class="name">{#each inName as p, i (i)}{@render part(p.text, p.mark)}{/each}</span></span
>

<style>
  .rp {
    display: flex;
    min-width: 0;
    white-space: pre;
  }
  .dir,
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* So much more than the name that the name's share rounds to nothing: a fraction of a pixel puts an ellipsis in it. */
  .dir {
    flex: 0 1000000 auto;
  }
  .name {
    flex: 0 1 auto;
  }
  .dir,
  .slash {
    color: var(--muted);
  }
  .slash {
    flex: none;
  }
  mark {
    color: inherit;
    background: color-mix(in srgb, var(--l0) 22%, transparent);
    border-radius: 2px;
  }
  /* As the graph marks a find match. */
  mark.find {
    background: color-mix(in srgb, var(--l4) 26%, transparent);
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--l4) 45%, transparent);
  }
</style>
