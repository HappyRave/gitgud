<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Row } from "$lib/content";
  import { currentSection, type Point } from "$lib/motion";
  import { LANE_X } from "$lib/rail";
  import { formatDate, type Release } from "$lib/release";
  import Rail from "./Rail.svelte";
  import TitleBar from "./TitleBar.svelte";

  let {
    active,
    latest,
    rows,
    pane = "History",
    children,
    rowEls = $bindable([]),
    nowDot = $bindable(),
  }: {
    active: "home" | "changelog";
    latest: Release;
    rows: Row[];
    pane?: string;
    children: Snippet;
    rowEls?: HTMLElement[];
    nowDot?: HTMLElement;
  } = $props();

  let main: HTMLElement;
  let current = $state("");
  let open = $state(false);

  const ROW_H = 32;
  const points = $derived(rows.map((r, i): Point => [LANE_X[r.lane ?? 0], 4 + ROW_H / 2 + i * ROW_H]));
  const head = $derived(rows.findIndex((r) => r.id === current));
  const now = $derived(rows[head] ?? rows.find((r) => !r.wip) ?? rows[0]);

  $effect(() => {
    let frame = 0;
    const spy = () => {
      frame = 0;
      const sections = [...main.querySelectorAll<HTMLElement>("[data-section]")];
      const tops = sections.map((s) => s.getBoundingClientRect().top + scrollY);
      const atBottom = scrollY + innerHeight >= document.documentElement.scrollHeight - 2;
      const i = currentSection(tops, scrollY + innerHeight * 0.35, atBottom);
      current = sections[i]?.dataset.section ?? "";
    };
    const queue = () => {
      frame ||= requestAnimationFrame(spy);
    };
    spy();
    addEventListener("scroll", queue, { passive: true });
    addEventListener("resize", queue);
    return () => {
      cancelAnimationFrame(frame);
      removeEventListener("scroll", queue);
      removeEventListener("resize", queue);
    };
  });
</script>

{#snippet refs(row: Row)}
  {#each row.refs ?? [] as [name, lane] (name)}
    <span class="chip" style:color={lane === 1 ? "var(--l1)" : "var(--l0)"}>{name}</span>
  {/each}
{/snippet}

<TitleBar {active} {latest} />

<div class="now">
  <button class="nowbtn" aria-expanded={open} onclick={() => (open = !open)}>
    <span class="dot" class:side={now.lane === 1} bind:this={nowDot}></span>
    <span class="t">{now.title}</span>
    <span class="chev" aria-hidden="true">▾</span>
  </button>
  {#if open}
    <ul class="drop">
      {#each rows as row (row.id)}
        <li><a href="#{row.id}" class:on={row.id === current} onclick={() => (open = false)}><span class="dot" class:wip={row.wip} class:side={row.lane === 1}></span>{row.title}</a></li>
      {/each}
    </ul>
  {/if}
</div>

<div class="body">
  <aside class="hist" aria-label="{pane} of this page">
    <div class="ph"><b>{pane}</b> · this page</div>
    <nav class="rows" style:height="{rows.length * ROW_H + 8}px">
      <Rail {rows} {points} {head} class="pane-rail" />
      {#each rows as row, i (row.id)}
        <a class="row" class:wip={row.wip} class:on={row.id === current} class:side={row.lane === 1} href="#{row.id}" bind:this={rowEls[i]} aria-current={row.id === current ? "location" : undefined}>
          <span class="t">{row.title}</span>
          {@render refs(row)}
          {#if row.id === current}<span class="chip head">HEAD</span>{/if}
          <span class="h">{row.hash}</span>
        </a>
      {/each}
    </nav>
    <div class="foot muted">{latest.tag} · Windows 10 / 11</div>
  </aside>
  <main bind:this={main}>
    {@render children()}
  </main>
</div>

<footer class="strip">
  <span>{latest.tag} · released {formatDate(latest.date)}</span>
  <span class="sp"></span>
  <span>MIT · free</span>
</footer>

<style>
  .body {
    display: grid;
    grid-template-columns: var(--pane-w) minmax(0, 1fr);
  }

  .hist {
    position: sticky;
    top: var(--bar-h);
    height: calc(100vh - var(--bar-h) - var(--strip-h));
    display: flex;
    flex-direction: column;
    border-right: 1px solid color-mix(in srgb, var(--line) calc(var(--p) * 100%), transparent);
  }

  .ph {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 30px;
    padding: 0 12px;
    border-bottom: 1px solid var(--line);
    font: 600 11px var(--mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    opacity: clamp(0, calc(var(--p) * 2 - 1), 1);
  }

  .ph b {
    color: var(--fg);
    font-weight: 600;
  }

  .rows {
    position: relative;
    padding-top: 4px;
  }

  .rows :global(.pane-rail) {
    z-index: 1;
    pointer-events: none;
    opacity: clamp(0, calc((var(--p) - 0.999) * 1000), 1);
  }

  .row {
    position: relative;
    display: flex;
    align-items: center;
    gap: 7px;
    height: 32px;
    padding: 0 12px 0 62px;
    font-size: 13.5px;
    white-space: nowrap;
  }

  .row.side {
    padding-left: 72px;
  }

  .row:hover {
    background: var(--hover);
  }

  .row.on {
    background: var(--sel);
  }

  :global(html[data-hero]) .row {
    background: none;
  }

  .row > * {
    opacity: clamp(0, calc(var(--p) * 6 - 5), 1);
  }

  .row .t {
    overflow: hidden;
    text-overflow: ellipsis;
    padding-right: 3px;
  }

  .row.wip .t {
    font-style: italic;
    color: var(--muted);
  }

  .row .chip {
    font-size: 10.5px;
    line-height: 16px;
  }

  .row .head {
    color: var(--l2);
  }

  .row .h {
    margin-left: auto;
    font: 11.5px var(--mono);
    color: var(--muted);
  }

  .foot {
    margin-top: auto;
    padding: 12px;
    border-top: 1px solid var(--line);
    font-size: 12.5px;
    opacity: clamp(0, calc(var(--p) * 2 - 1), 1);
  }

  main {
    min-width: 0;
  }

  .strip {
    position: sticky;
    bottom: 0;
    z-index: 20;
    display: flex;
    align-items: center;
    gap: 14px;
    height: var(--strip-h);
    padding: 0 12px;
    border-top: 1px solid var(--line);
    background: var(--bg);
    font: 11.5px var(--mono);
    color: var(--muted);
    opacity: clamp(0, calc(var(--p) * 1.6 - 0.4), 1);
  }

  .strip .sp {
    flex: 1;
  }

  /* -- Phones: the History pane folds into a bar under the title bar. */
  .now {
    display: none;
  }

  .dot {
    flex: none;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--l2);
  }

  .drop .dot {
    background: var(--l0);
  }

  .dot.side,
  .drop .dot.side {
    background: var(--l1);
  }

  .drop .dot.wip {
    background: none;
    border: 2px dashed var(--l0);
  }

  @media (max-width: 759px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
    }

    .hist {
      display: none;
    }

    .now {
      display: block;
      position: sticky;
      top: var(--bar-h);
      z-index: 19;
      background: var(--bg);
      border-bottom: 1px solid color-mix(in srgb, var(--line) calc(var(--p) * 100%), transparent);
    }

    .nowbtn {
      all: unset;
      box-sizing: border-box;
      display: flex;
      align-items: center;
      gap: 10px;
      width: 100%;
      height: 40px;
      padding: 0 16px;
      font-size: 14px;
      cursor: pointer;
    }

    .nowbtn .t,
    .nowbtn .chev {
      opacity: clamp(0, calc(var(--p) * 6 - 5), 1);
    }

    .nowbtn .dot {
      opacity: clamp(0, calc((var(--p) - 0.999) * 1000), 1);
    }

    .chev {
      margin-left: auto;
      color: var(--muted);
    }

    .drop {
      position: absolute;
      left: 0;
      right: 0;
      top: 100%;
      background: var(--bg);
      border-bottom: 1px solid var(--line);
      box-shadow: 0 12px 30px rgb(0 0 0 / 0.25);
      padding: 6px 0;
    }

    .drop a {
      display: flex;
      align-items: center;
      gap: 10px;
      padding: 9px 16px;
      font-size: 14px;
    }

    .drop a.on {
      background: var(--sel);
    }

    .strip span:last-child {
      display: none;
    }
  }
</style>
