<script lang="ts">
  import { SUB, type Row } from "$lib/content";
  import { clamp, fade, lerp, lerpPoints, morph, progress, type Point } from "$lib/motion";
  import { LANE_X } from "$lib/rail";
  import { formatDate, type Release } from "$lib/release";
  import Rail from "./Rail.svelte";

  let {
    rows,
    rowEls,
    nowDot,
    track,
    title,
    latest,
  }: { rows: Row[]; rowEls: HTMLElement[]; nowDot?: HTMLElement; track?: HTMLElement; title?: HTMLElement; latest: Release } = $props();

  let copy: HTMLElement;
  let headline: HTMLElement;
  let p = $state(0);
  let points = $state<Point[]>([]);

  const center = (el: Element): Point => {
    const r = el.getBoundingClientRect();
    return [r.left + r.width / 2, r.top + r.height / 2];
  };

  $effect(() => {
    if (!track || !title || rowEls.length < rows.length) {
      return;
    }
    const root = document.documentElement;
    let frame = 0;
    const draw = () => {
      frame = 0;
      const phone = innerWidth < 760;
      p = progress(scrollY, track!.offsetHeight);
      root.style.setProperty("--p", String(p));
      root.toggleAttribute("data-hero", p < 1);

      // The tall graph beside the headline, then the same rows in the History pane (or the phone bar's dot).
      const n = rows.length;
      const x0 = phone ? 26 : clamp(innerWidth * 0.2, 90, 300);
      const y0 = phone ? 110 : innerHeight * 0.14;
      const step = Math.min(phone ? 52 : 74, (innerHeight * (phone ? 0.8 : 0.84) - y0) / (n - 1));
      const hero = rows.map((r, i): Point => [x0 + (r.lane ? 34 : 0), y0 + i * step]);
      const pane = rows.map((r, i): Point => {
        if (phone) {
          return nowDot ? center(nowDot) : [26, 60];
        }
        const box = rowEls[i].getBoundingClientRect();
        return [box.left + LANE_X[r.lane ?? 0], box.top + box.height / 2];
      });
      points = lerpPoints(hero, pane, p);

      // The headline travels into the first commit's title.
      const to = title!.getBoundingClientRect();
      const size = (el: Element) => parseFloat(getComputedStyle(el).fontSize);
      const m = morph([copy.offsetLeft, copy.offsetTop], [copy.offsetLeft + headline.offsetLeft, copy.offsetTop + headline.offsetTop], size(headline), [to.left, to.top], size(title!));
      copy.style.transform = `translate(${m.tx * p}px, ${m.ty * p}px) scale(${lerp(1, m.k, p)})`;
    };
    const queue = () => {
      frame ||= requestAnimationFrame(draw);
    };
    draw();
    addEventListener("scroll", queue, { passive: true });
    addEventListener("resize", queue);
    return () => {
      cancelAnimationFrame(frame);
      removeEventListener("scroll", queue);
      removeEventListener("resize", queue);
      root.style.removeProperty("--p");
      root.removeAttribute("data-hero");
    };
  });
</script>

<div class="hero" class:gone={p >= 1} style:--rest={1 - fade(p, 0, 0.33)}>
  {#if points.length}
    <Rail {rows} {points} head={-1} radius={lerp(10, 5, p)} />
  {/if}
  <div class="copy" bind:this={copy} style:opacity={p >= 0.995 ? 0 : 1} style:pointer-events={p < 0.5 ? "auto" : "none"}>
    <a class="pill" href={latest.url}><b>{latest.tag}</b> released {formatDate(latest.date)} →</a>
    <h1 bind:this={headline}>Git, at a glance.</h1>
    <p>{SUB}</p>
    <a class="btn pri" href={latest.installer ?? latest.url}>Download for Windows</a>
    <div class="meta">{latest.tag} · Windows 10 / 11 · x64 · installer or portable</div>
  </div>
  <div class="hint" style:opacity={1 - fade(p, 0, 0.08)}>scroll</div>
</div>

<style>
  .hero {
    position: fixed;
    inset: 0;
    z-index: 30;
    pointer-events: none;
  }

  .hero.gone {
    visibility: hidden;
  }

  .copy {
    position: absolute;
    left: max(40vw, 380px);
    top: 15vh;
    width: min(56vw, 760px);
    transform-origin: 0 0;
  }

  .copy > :not(h1) {
    opacity: var(--rest);
  }

  .pill {
    display: inline-flex;
    gap: 8px;
    align-items: center;
    font: 12.5px var(--mono);
    padding: 3px 11px;
    border-radius: 99px;
    border: 1px solid var(--line);
    color: var(--muted);
  }

  .pill b {
    color: var(--l2);
    font-weight: 600;
  }

  h1 {
    font-size: clamp(48px, 6vw, 80px);
    line-height: 1;
    letter-spacing: -0.03em;
    margin: 18px 0 18px;
    white-space: nowrap;
  }

  p {
    font-size: 18.5px;
    color: var(--muted);
    max-width: 46ch;
    margin-bottom: 26px;
  }

  .meta {
    margin-top: 10px;
    font: 12.5px var(--mono);
    color: var(--muted);
  }

  .hint {
    position: absolute;
    left: 50%;
    bottom: calc(var(--strip-h) + 18px);
    transform: translateX(-50%);
    font: 12px var(--mono);
    color: var(--muted);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }

  .hint::after {
    content: "";
    width: 2px;
    height: 22px;
    background: linear-gradient(var(--muted), transparent);
    animation: drip 1.6s ease-in-out infinite;
  }

  @keyframes drip {
    0% {
      transform: scaleY(0);
      transform-origin: top;
    }
    60% {
      transform: scaleY(1);
      transform-origin: top;
    }
    100% {
      transform: scaleY(1);
      opacity: 0;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .hint::after {
      animation: none;
    }
  }

  @media (max-width: 759px) {
    .copy {
      left: 62px;
      top: 84px;
      width: calc(100vw - 78px);
    }

    h1 {
      font-size: 40px;
      white-space: normal;
    }

    p {
      font-size: 16px;
    }
  }
</style>
