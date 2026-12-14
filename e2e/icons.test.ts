import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { desktopSize, STATES } from "./states.ts";

const SCALES = [1, 1.25, 1.5, 1.75, 2];
// The toolbar's icons are fitted to within a quarter pixel of the label's capitals; no icon may miss by more than half a pixel.

interface Measured {
  label: string;
  /** Icon ink centre minus the label's capital "H" ink centre, device pixels (+ = icon lower). */
  off: number;
}

// A dialog's buttons carry no icons; the states with a toolbar do.
for (const state of STATES.filter((s) => s.toolbar.length)) for (const scale of SCALES) {
  test(`icons sit on their labels' centreline at ${scale * 100}% (${state.name})`, async (t) => {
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

    const count = await page.evaluate(() => {
      const all = [...document.querySelectorAll("button")].filter((b) => {
        const r = b.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return r.width > 0 && r.bottom <= innerHeight && b.contains(hit) && b.querySelector(".icon:not(.free) svg") && b.textContent!.trim();
      });
      (window as unknown as { __buttons: HTMLButtonElement[] }).__buttons = all;
      return all.length;
    });
    assert.ok(count >= 8, `only ${count} icon buttons on screen`);

    const measured: Measured[] = [];
    for (let i = 0; i < count; i++) {
      // The label becomes "H" and everything white on black, so the ink is exactly the icon and a capital.
      const meta = await page.evaluate((i) => {
        const b = (window as unknown as { __buttons: HTMLButtonElement[] }).__buttons[i];
        const label = b.textContent!.trim().replace(/\s+/g, " ");
        const icon = b.querySelector(".icon:not(.free)")!;
        const texts: Text[] = [];
        const walk = document.createTreeWalker(icon.parentElement!, NodeFilter.SHOW_TEXT);
        while (walk.nextNode()) {
          if (walk.currentNode.textContent!.trim()) {
            texts.push(walk.currentNode as Text);
          }
        }
        if (!texts.length) {
          return null;
        }
        const styled = [b, ...b.querySelectorAll<HTMLElement>("*")].map((e) => [e, e.getAttribute("style")] as const);
        (window as unknown as { __undo: unknown }).__undo = [texts.map((t) => [t, t.textContent]), styled];
        texts.forEach((t, k) => (t.textContent = k ? "" : "H"));
        for (const [e] of styled) {
          e.style.cssText += ";color:#fff!important;background:#000!important;border-color:#000!important;opacity:1!important;box-shadow:none!important;outline:none!important";
        }
        const br = b.getBoundingClientRect();
        const sr = icon.querySelector("svg")!.getBoundingClientRect();
        const range = document.createRange();
        range.selectNodeContents(texts[0]);
        const tr = range.getBoundingClientRect();
        return { label, icon: [sr.left - br.left, sr.right - br.left], text: [tr.left - br.left, tr.right - br.left], box: { x: br.left, y: br.top, width: br.width, height: br.height } };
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
          // Ink centre of a column range, edges read to a fraction of a row as `inkEdges` in $lib/iconRaster does.
          // The outer device row on each side is the border, or the page behind a fractional box.
          const centre = ([x0, x1]: number[]) => {
            const p = [0];
            for (let y = 1; y < c.height - 1; y++) {
              let m = 0;
              for (let x = Math.max(0, Math.floor(x0 * scale)); x < Math.min(c.width, Math.ceil(x1 * scale)); x++) {
                const o = (y * c.width + x) * 4;
                m = Math.max(m, Math.min(px[o], px[o + 1], px[o + 2]) / 255);
              }
              p.push(m);
            }
            p.push(0);
            const first = p.findIndex((v) => v >= 0.1);
            const last = p.findLastIndex((v) => v >= 0.1);
            return (first + 1 - p[first] + last + p[last]) / 2;
          };
          return centre(meta.icon) - centre(meta.text);
        },
        { png, meta, scale },
      );
      measured.push({ label: meta.label, off });
    }

    for (const name of state.toolbar) {
      // A count follows some labels: "Pull 2".
      const m = measured.find((m) => m.label === name || m.label.startsWith(`${name} `) || new RegExp(`^${name}\\d+$`).test(m.label));
      assert.ok(m, `${name} wasn't measured (measured: ${measured.map((m) => m.label).join(", ")})`);
      assert.ok(Math.abs(m.off) <= 0.25, `${name}: icon ${m.off.toFixed(2)} px off its label's centre`);
    }
    const failures = measured.filter((m) => Math.abs(m.off) > 0.5).map((m) => `${m.label}: icon ${m.off.toFixed(2)} px off its label's centre`);
    assert.deepEqual(failures, []);
  });
}
