import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { desktopSize, STATES } from "./states.ts";

const SCALES = [1, 1.25, 1.5, 1.75, 2];
// The title bar keeps its own pixel tuning (decisions.md, N2 / H4); list rows tile and may sit half a pixel high.
const SKIP = /\b(tab|hb|it|bare|link)\b/;

interface Box {
  label: string;
  /** The label's capital "H" ink centre minus the box's painted centre, device pixels (+ = text lower). */
  off: number;
  /** Each count's or key hint's baseline minus the label's, device pixels (+ = lower). */
  asides: number[];
}

for (const state of STATES) for (const scale of SCALES) {
  test(`framed labels sit on their box's centre at ${scale * 100}% (${state.name})`, async (t) => {
    const repo = state.make();
    t.after(() => repo.remove());

    const app = await launchApp({
      GITGUD_OPEN: repo.path,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=9333 --force-device-scale-factor=${scale}`,
    });
    t.after(() => app.close());
    const { page } = app;
    await page.getByRole("list", { name: "Changes" }).waitFor({ timeout: 10_000 });
    await desktopSize(page);
    assert.equal(await page.evaluate(() => devicePixelRatio), scale);
    await state.settle(page);
    await page.addStyleTag({ content: "*, *::before, *::after { transition: none !important; animation: none !important; }" });
    await page.mouse.move(1, 1);
    await page.waitForFunction(() => !document.querySelector(".ripple"));

    const count = await page.evaluate((skip) => {
      const all = [...document.querySelectorAll("button")].filter((b) => {
        const r = b.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return r.width > 0 && r.bottom <= innerHeight && b.contains(hit) && /[A-Za-z]/.test(b.textContent!) && !new RegExp(skip).test(b.className);
      });
      (window as unknown as { __boxes: HTMLButtonElement[] }).__boxes = all;
      return all.length;
    }, SKIP.source);
    assert.ok(count >= state.least, `only ${count} labelled buttons on screen`);

    const measured: Box[] = [];
    for (let i = 0; i < count; i++) {
      // The label and each count or key hint become "H", the box black in a magenta ring, so the ink is
      // capitals and the box's edges read exactly.
      const meta = await page.evaluate((i) => {
        const b = (window as unknown as { __boxes: HTMLButtonElement[] }).__boxes[i];
        const label = b.textContent!.trim().replace(/\s+/g, " ");
        const textsIn = (el: Element, ink: RegExp) => {
          const found: Text[] = [];
          const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
          while (walk.nextNode()) {
            if (ink.test(walk.currentNode.textContent!)) {
              found.push(walk.currentNode as Text);
            }
          }
          return found;
        };
        const text = textsIn(b, /[A-Za-z]/).find((t) => !t.parentElement!.closest(".k, .ab"));
        if (!text) {
          return null;
        }
        const asides = [...b.querySelectorAll(".k, .ab")].map((el) => textsIn(el, /[A-Za-z0-9]/)).filter((t) => t.length);
        const styled = [b, ...b.querySelectorAll<HTMLElement>("*")].map((e) => [e, e.getAttribute("style")] as const);
        const changed = [text, ...asides.flat()];
        (window as unknown as { __undo: unknown }).__undo = [changed.map((t) => [t, t.textContent]), styled];
        text.textContent = "H";
        for (const texts of asides) {
          texts.forEach((t, k) => (t.textContent = k ? "" : "H"));
        }
        for (const [e] of styled) {
          e.style.cssText += ";color:#fff!important;background:#000!important;border-color:#000!important;opacity:1!important;box-shadow:none!important;outline:none!important";
        }
        for (const e of b.querySelectorAll<HTMLElement>("svg, .icon")) {
          e.style.visibility = "hidden";
        }
        b.style.cssText += ";border-radius:0!important;box-shadow:0 0 0 3px #f0f!important";
        const br = b.getBoundingClientRect();
        const span = (t: Text) => {
          const range = document.createRange();
          range.selectNodeContents(t);
          const r = range.getBoundingClientRect();
          return [r.left - br.left, r.right - br.left];
        };
        return {
          label,
          text: span(text),
          asides: asides.map((t) => span(t[0])),
          h: br.height,
          at: [br.left, br.top],
          box: { x: Math.max(0, br.left - 2), y: Math.max(0, br.top - 2), width: br.width + 4, height: br.height + 4 },
        };
      }, i);
      if (!meta) {
        continue;
      }
      const png = (await page.screenshot({ scale: "device", clip: meta.box })).toString("base64");
      await page.evaluate(() => {
        const [texts, styled] = (window as unknown as { __undo: [[Text, string][], [HTMLElement, string | null][]] }).__undo;
        for (const [t, v] of texts) {
          t.textContent = v;
        }
        for (const [e, s] of styled) {
          if (s === null) {
            e.removeAttribute("style");
          } else {
            e.setAttribute("style", s);
          }
        }
      });
      const { off, asides } = await page.evaluate(
        async ({ png, meta, scale }) => {
          const img = new Image();
          img.src = `data:image/png;base64,${png}`;
          await img.decode();
          const c = document.createElement("canvas");
          c.width = img.width;
          c.height = img.height;
          const g = c.getContext("2d")!;
          g.drawImage(img, 0, 0);
          const px = g.getImageData(0, 0, c.width, c.height).data;
          const ox = (meta.at[0] - meta.box.x) * scale;
          const oy = (meta.at[1] - meta.box.y) * scale;
          // A capital's top and bottom (its baseline) in a column range, read to a fraction of a row from
          // antialiased coverage.
          const edges = ([x0, x1]: number[]) => {
            const cov: number[] = [];
            for (let y = 0; y < c.height; y++) {
              let m = 0;
              if (y >= Math.ceil(oy) + 1 && y < Math.floor(oy + meta.h * scale) - 1) {
                for (let x = Math.floor(ox + x0 * scale); x < Math.ceil(ox + x1 * scale); x++) {
                  const o = (y * c.width + x) * 4;
                  m = Math.max(m, Math.min(px[o], px[o + 1], px[o + 2]) / 255);
                }
              }
              cov.push(m);
            }
            const first = cov.findIndex((v) => v >= 0.1);
            const last = cov.findLastIndex((v) => v >= 0.1);
            return { top: first + 1 - cov[first], bottom: last + cov[last] };
          };
          const ink = edges(meta.text);
          const cap = (ink.top + ink.bottom) / 2;
          // The box as painted: black rows inside the ring, in a column just inside its left edge.
          const bx = Math.round(ox + 1.5 * scale);
          const black = (y: number) => {
            const o = (y * c.width + bx) * 4;
            return px[o] < 60 && px[o + 1] < 60 && px[o + 2] < 60;
          };
          let top = Math.round(oy + (meta.h * scale) / 2);
          let bottom = top;
          while (top > 0 && black(top - 1)) {
            top--;
          }
          while (bottom < c.height && black(bottom)) {
            bottom++;
          }
          return { off: cap - (top + bottom) / 2, asides: meta.asides.map((a) => edges(a).bottom - ink.bottom) };
        },
        { png, meta, scale },
      );
      // A label cut out of sight inks nothing here.
      if (Number.isFinite(off)) {
        measured.push({ label: meta.label, off, asides: asides.filter(Number.isFinite) });
      }
    }

    assert.ok(measured.length >= state.least, `only ${measured.length} labels measured`);
    const failures = measured.flatMap((m) => [
      ...(Math.abs(m.off) > 0.25 ? [`${m.label}: capitals ${m.off.toFixed(2)} px off the box's centre`] : []),
      // Baselines land on whole device rows, so a real miss is half a pixel or more; below that it is two
      // fonts' antialiasing (a bold mono "H" beside a Segoe one).
      ...m.asides.filter((a) => Math.abs(a) > 0.4).map((a) => `${m.label}: a count or key ${a.toFixed(2)} px off the label's baseline`),
    ]);
    assert.deepEqual(failures, []);
    if (state.name !== "unpublished") {
      assert.ok(
        measured.some((m) => m.asides.length > 0),
        `no count or key hint measured (measured: ${measured.map((m) => m.label).join(", ")})`,
      );
    } else {
      // A file's diff header: its "staged" tag on the path's baseline (Max, 2026-12-11).
      await page.getByRole("button", { name: "Stage all (Changes)" }).click();
      await page.getByRole("list", { name: "Staged" }).getByRole("button", { name: "a.txt", exact: true }).click();
      await page.locator(".fbar .tag").waitFor({ timeout: 10_000 });
      const apart = await page.evaluate(() => {
        const baseline = (el: Element) => {
          const probe = document.createElement("span");
          probe.style.cssText = "display:inline-block;width:0;height:0;vertical-align:baseline";
          el.append(probe);
          const y = probe.getBoundingClientRect().bottom;
          probe.remove();
          return y;
        };
        const bar = document.querySelector(".fbar")!;
        return (baseline(bar.querySelector(".tag")!) - baseline(bar.querySelector(".file b")!)) * devicePixelRatio;
      });
      assert.ok(Math.abs(apart) < 0.5, `the diff header's tag sits ${apart.toFixed(2)} device px off the path's baseline`);
    }
  });
}
