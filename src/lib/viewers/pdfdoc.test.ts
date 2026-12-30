import type { PDFDocumentProxy } from "pdfjs-dist";
import { describe, expect, it, vi } from "vitest";
import { cancelRender, renderPage } from "./pdfdoc";

vi.mock("pdfjs-dist", () => ({
  GlobalWorkerOptions: {},
  RenderingCancelledException: class extends Error {},
  Util: { transform: (_: number[], t: number[]) => t },
}));

/** A document whose pages wait to be opened; `drawn` lists the pages that reached the canvas. */
function heldDoc() {
  const opens = new Map<number, () => void>();
  const drawn: number[] = [];
  const page = (n: number) => ({
    getViewport: ({ scale }: { scale: number }) => ({ width: 100 * scale, height: 200 * scale, transform: [] }),
    cleanup: () => {},
    render: () => {
      drawn.push(n);
      return { promise: Promise.resolve(), cancel: () => {} };
    },
  });
  const doc = { getPage: (n: number) => new Promise((resolve) => opens.set(n, () => resolve(page(n)))) } as unknown as PDFDocumentProxy;
  const open = async (n: number) => {
    await vi.waitFor(() => expect(opens.has(n)).toBe(true));
    opens.get(n)!();
  };
  return { doc, drawn, open };
}

describe("renderPage", () => {
  it("draws only the page asked for last, whichever opens last", async () => {
    const { doc, drawn, open } = heldDoc();
    const canvas = document.createElement("canvas");
    const first = renderPage(doc, 0, canvas, 50, []);
    const second = renderPage(doc, 1, canvas, 50, []);
    await open(2);
    expect(await second).toEqual({ width: 50, height: 100, boxes: [] });
    await open(1);
    expect(await first).toBeNull();
    expect(drawn).toEqual([2]);
  });

  it("draws nothing once cancelled while its page opens", async () => {
    const { doc, drawn, open } = heldDoc();
    const canvas = document.createElement("canvas");
    const only = renderPage(doc, 0, canvas, 50, []);
    await cancelRender(canvas);
    await open(1);
    expect(await only).toBeNull();
    expect(drawn).toEqual([]);
  });
});
