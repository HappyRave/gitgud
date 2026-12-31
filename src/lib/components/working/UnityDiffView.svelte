<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import type { UnityYamlDiff } from "$lib/api";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import { plural } from "$lib/text";
  import LongText, { LONG_TEXT } from "$lib/components/chrome/LongText.svelte";

  let {
    diff,
  }: {
    diff: UnityYamlDiff;
  } = $props();

  let filter = $state("");
  /** The filter applied: typing settles before a scene's thousands of objects are searched. */
  let query = $state("");
  let typing: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(typing));

  function onFilter() {
    clearTimeout(typing);
    typing = setTimeout(() => (query = filter.trim().toLowerCase()), 120);
  }

  /** Each object's and property's searchable text, lowercased once per diff. */
  const index = $derived(
    diff.objects.map((obj) => ({
      obj,
      header: `${obj.objectPath}\0${obj.component}\0${obj.fileId}`.toLowerCase(),
      props: obj.properties.map((p) => `${p.property}\0${p.beforeDisplay ?? p.before ?? ""}\0${p.afterDisplay ?? p.after ?? ""}`.toLowerCase()),
    })),
  );

  const filtered = $derived.by(() => {
    const q = query;
    if (!q) {
      return diff.objects;
    }
    return index.flatMap(({ obj, header, props }) => {
      if (header.includes(q)) {
        return [obj];
      }
      const properties = obj.properties.filter((_, i) => props[i].includes(q));
      return properties.length ? [{ ...obj, properties }] : [];
    });
  });

  /** Cards drawn as they near the view: a big scene changes thousands of objects. */
  const CARDS = 50;
  const cardBlocks = $derived(blocks(filtered, CARDS));
  const cardsShown = new DrawnBlocks();
  let cardsEl = $state<HTMLElement | null>(null);
  $effect(() => {
    void filtered;
    untrack(() => cardsShown.reset());
  });
  $effect(() => {
    if (cardsEl) {
      return cardsShown.watch(cardsEl);
    }
  });

  /** Properties drawn per card, doubled by its "Show more": an array can have thousands. */
  const PROPERTIES = 200;
  /** The cards showing more, by object. */
  const shown = new SvelteMap<string, number>();
  type Card = UnityYamlDiff["objects"][number];
  const cardKey = (obj: Card) => `${obj.fileId}-${obj.kind}`;
  const shownOf = (obj: Card) => shown.get(cardKey(obj)) ?? PROPERTIES;
  $effect(() => {
    void diff.path;
    untrack(() => shown.clear());
  });

  function kindLabel(kind: string): string {
    if (kind === "added") {
      return "Added";
    }
    if (kind === "removed") {
      return "Removed";
    }
    return "Modified";
  }
</script>

{#snippet value(text: string, other: string)}{#if text.length > LONG_TEXT}<LongText {text} {other} />{:else}{text}{/if}{/snippet}

<div class="udiff" aria-label="Structural Unity diff for {diff.path}">
  <div class="bar">
    <span class="counts">
      <span class="c-add">+{plural(diff.addedObjects, "object")}</span>
      <span class="c-rem">−{diff.removedObjects}</span>
      <span>~{plural(diff.modifiedProperties, "property", "properties")}</span>
    </span>
    <input
      type="search"
      class="flt"
      bind:value={filter}
      oninput={onFilter}
      placeholder="Filter objects or properties…"
      aria-label="Filter objects or properties"
    />
  </div>

  {#if filtered.length === 0}
    <p class="note">
      {diff.objects.length === 0 ? "No Unity YAML property changes detected." : "No matching objects or properties."}
    </p>
  {:else}
    <div class="cards" bind:this={cardsEl}>
      {#each cardBlocks as block, b (b)}
        {#if !cardsShown.drawn.has(b)}
          <div
            class="spacer"
            aria-hidden="true"
            style:height="{block.reduce((n, o) => n + 34 + Math.min(o.properties.length, PROPERTIES) * 20, 0)}px"
            use:cardsShown.spacer={b}
          ></div>
        {:else}
          {#each block as obj, oi (`${obj.fileId}-${obj.kind}-${oi}`)}
            <section class="card">
              <header class="ch">
                <span class="badge k-{obj.kind}">{kindLabel(obj.kind)}</span>
                <strong class="opath">{obj.objectPath}</strong>
                <span class="comp">› {obj.component}</span>
                <span class="fid mono">&amp;{obj.fileId}</span>
              </header>
              {#if obj.properties.length > 0}
                <table class="ptbl">
                  <tbody>
                    {#each obj.properties.slice(0, shownOf(obj)) as prop, pi (`${prop.property}-${pi}`)}
                      {@const old = prop.beforeDisplay ?? prop.before ?? "∅"}
                      {@const now = prop.afterDisplay ?? prop.after ?? "∅"}
                      <tr>
                        <td class="pname mono">{prop.property}</td>
                        <td class="pval old mono" title={(prop.before ?? "∅").slice(0, LONG_TEXT)}>{@render value(old, now)}</td>
                        <td class="arr">→</td>
                        <td class="pval new mono" title={(prop.after ?? "∅").slice(0, LONG_TEXT)}>{@render value(now, old)}</td>
                      </tr>
                    {/each}
                    {#if obj.properties.length > shownOf(obj)}
                      <tr>
                        <td class="rest" colspan="4">
                          {(obj.properties.length - shownOf(obj)).toLocaleString("en-US")} more properties
                          <button type="button" class="sm" onclick={() => shown.set(cardKey(obj), shownOf(obj) * 2)}>Show more</button>
                        </td>
                      </tr>
                    {/if}
                  </tbody>
                </table>
              {/if}
            </section>
          {/each}
        {/if}
      {/each}
    </div>
  {/if}
</div>

<style>
  .udiff {
    display: flex;
    flex-direction: column;
    min-height: 0;
    flex: 1;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    background: var(--bg);
    font-size: 11.5px;
  }
  .counts {
    display: inline-flex;
    gap: 8px;
    color: var(--muted);
    white-space: nowrap;
  }
  .c-add {
    color: var(--l2);
  }
  .c-rem {
    color: var(--bad-ink);
  }
  .flt {
    flex: 1;
    min-width: 120px;
    height: 22px;
    font-size: 11.5px;
    padding: 0 7px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--panel);
    color: var(--fg);
  }
  .flt:focus {
    outline: none;
    border-color: var(--l0);
  }
  .cards {
    flex: 1;
    overflow: auto;
    padding: 8px 10px;
    display: grid;
    grid-auto-rows: max-content;
    gap: 8px;
    align-content: start;
  }
  .card {
    margin: 0;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--panel);
    overflow: hidden;
  }
  .ch {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 8px;
    background: var(--bg);
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .badge {
    font: 600 10px var(--mono);
    padding: 1px 5px;
    border-radius: 3px;
    text-transform: uppercase;
  }
  .k-added {
    background: var(--add);
    color: var(--add-ink);
  }
  .k-removed {
    background: var(--del);
    color: var(--bad-ink);
  }
  .k-modified {
    background: var(--sel);
    color: var(--l0);
  }
  .comp {
    color: var(--muted);
  }
  .fid {
    margin-left: auto;
    color: var(--muted);
    font-size: 11px;
  }
  .ptbl {
    width: 100%;
    border-collapse: collapse;
    font-size: 11.5px;
  }
  .ptbl td {
    padding: 3px 8px;
    border-top: 1px solid var(--line);
    vertical-align: top;
  }
  .ptbl tr:first-child td {
    border-top: 0;
  }
  .pname {
    width: 34%;
    color: var(--fg);
    word-break: break-word;
  }
  .pval {
    word-break: break-word;
  }
  .pval.old {
    color: var(--bad-ink);
    background: var(--del);
  }
  .pval.new {
    color: var(--add-ink);
    background: var(--add);
  }
  .arr {
    width: 18px;
    text-align: center;
    color: var(--muted);
  }
  .rest {
    color: var(--muted);
  }
  .note {
    margin: 12px 10px;
    color: var(--muted);
  }
</style>
