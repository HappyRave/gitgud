import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

const SCALES = [1, 1.25, 1.5, 1.75, 2];
// The title bar keeps its own pixel tuning (decisions.md, N2 / H4); list rows tile and may sit half a pixel high.
const SKIP = /\b(tab|hb|it|bare|link)\b/;

interface Box {
  label: string;
  /** The label's capital "H" ink centre minus the box's painted centre, device pixels (+ = text lower). */
  off: number;
}

for (const scale of SCALES) {
  test(`framed labels sit on their box's centre at ${scale * 100}%`, async (t) => {
    const repo = new TestRepo();
    t.after(() => repo.remove());
    repo.write("a.txt", "a\n").commitAll("first commit");
    repo.write("a.txt", "a changed\n");

    const app = await launchApp({
      GITGUD_OPEN: repo.path,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=9333 --force-device-scale-factor=${scale}`,
    });
    t.after(() => app.close());
    const { page } = app;
    await page.getByRole("list", { name: "Changes" }).waitFor({ timeout: 10_000 });
    assert.equal(await page.evaluate(() => devicePixelRatio), scale);
    await page.addStyleTag({ content: "*, *::before, *::after { transition: none !important; animation: none !important; }" });
    await page.mouse.move(1, 1);

    const count = await page.evaluate((skip) => {
      const all = [...document.querySelectorAll("button")].filter((b) => {
        const r = b.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return r.width > 0 && r.bottom <= innerHeight && b.contains(hit) && /[A-Za-z]/.test(b.textContent!) && !new RegExp(skip).test(b.className);
      });
      (window as unknown as { __boxes: HTMLButtonElement[] }).__boxes = all;
      return all.length;
    }, SKIP.source);
    assert.ok(count >= 3, `only ${count} labelled buttons on screen`);

    const measured: Box[] = [];
    for (let i = 0; i < count; i++) {
      // The label becomes "H", the box black in a magenta ring, so the ink is a capital and the box's edges read exactly.
      const meta = await page.evaluate((i) => {
        const b = (window as unknown as { __boxes: HTMLButtonElement[] }).__boxes[i];
        const label = b.textContent!.trim().replace(/\s+/g, " ");
        const walk = document.createTreeWalker(b, NodeFilter.SHOW_TEXT);
        let text: Text | null = null;
        while (walk.nextNode()) {
          if (/[A-Za-z]/.test(walk.currentNode.textContent!)) {
            text = walk.currentNode as Text;
            break;
          }
        }
        const styled = [b, ...b.querySelectorAll<HTMLElement>("*")].map((e) => [e, e.getAttribute("style")] as const);
        (window as unknown as { __undo: unknown }).__undo = [text, text!.textContent, styled];
        text!.textContent = "H";
        for (const [e] of styled) {
          e.style.cssText += ";color:#fff!important;background:#000!important;border-color:#000!important;opacity:1!important;box-shadow:none!important;outline:none!important";
        }
        for (const e of b.querySelectorAll<HTMLElement>("svg, .icon, .k, .ab")) {
          e.style.visibility = "hidden";
        }
        b.style.cssText += ";border-radius:0!important;box-shadow:0 0 0 3px #f0f!important";
        const br = b.getBoundingClientRect();
        const range = document.createRange();
        range.selectNodeContents(text!);
        const tr = range.getBoundingClientRect();
        return { label, text: [tr.left - br.left, tr.right - br.left], h: br.height, at: [br.left, br.top], box: { x: Math.max(0, br.left - 2), y: Math.max(0, br.top - 2), width: br.width + 4, height: br.height + 4 } };
      }, i);
      const png = (await page.screenshot({ scale: "device", clip: meta.box })).toString("base64");
      await page.evaluate(() => {
        const [text, value, styled] = (window as unknown as { __undo: [Text, string, [HTMLElement, string | null][]] }).__undo;
        text.textContent = value;
        for (const [e, s] of styled) {
          if (s === null) {
            e.removeAttribute("style");
          } else {
            e.setAttribute("style", s);
          }
        }
      });
      const off = await page.evaluate(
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
          // The capital's rows, edges read to a fraction of a row from antialiased coverage.
          const cov: number[] = [];
          for (let y = 0; y < c.height; y++) {
            let m = 0;
            if (y >= Math.ceil(oy) + 1 && y < Math.floor(oy + meta.h * scale) - 1) {
              for (let x = Math.floor(ox + meta.text[0] * scale); x < Math.ceil(ox + meta.text[1] * scale); x++) {
                const o = (y * c.width + x) * 4;
                m = Math.max(m, Math.min(px[o], px[o + 1], px[o + 2]) / 255);
              }
            }
            cov.push(m);
          }
          const first = cov.findIndex((v) => v >= 0.1);
          const last = cov.findLastIndex((v) => v >= 0.1);
          const cap = (first + 1 - cov[first] + last + cov[last]) / 2;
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
          return cap - (top + bottom) / 2;
        },
        { png, meta, scale },
      );
      // A label cut out of sight inks nothing here.
      if (Number.isFinite(off)) {
        measured.push({ label: meta.label, off });
      }
    }

    assert.ok(measured.length >= 3, `only ${measured.length} labels measured`);
    for (const m of measured) {
      assert.ok(Math.abs(m.off) <= 0.25, `${m.label}: capitals ${m.off.toFixed(2)} px off the box's centre`);
    }
  });
}
