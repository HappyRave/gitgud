import type { Page } from "playwright-core";

/** The button labels on screen whose letters are cut at the top or bottom by a box around them. */
export const cutLabels = (page: Page) =>
  page.evaluate(() => {
    const pen = document.createElement("canvas").getContext("2d")!;
    const cut: string[] = [];
    for (const button of document.querySelectorAll("button")) {
      const texts = document.createTreeWalker(button, NodeFilter.SHOW_TEXT);
      for (let text = texts.nextNode(); text; text = texts.nextNode()) {
        const words = text.textContent!.trim();
        const range = document.createRange();
        range.selectNodeContents(text);
        const line = range.getClientRects()[0];
        if (!words || !line) {
          continue;
        }
        const style = getComputedStyle(text.parentElement!);
        pen.font = style.font;
        const ink = pen.measureText(style.textTransform === "uppercase" ? words.toUpperCase() : words);
        const baseline = line.top + ink.fontBoundingBoxAscent;
        const top = baseline - ink.actualBoundingBoxAscent;
        const bottom = baseline + ink.actualBoundingBoxDescent;
        for (let box = text.parentElement; box; box = box.parentElement) {
          const { overflowY } = getComputedStyle(box);
          if (overflowY === "auto" || overflowY === "scroll") {
            break;
          }
          const edge = box.getBoundingClientRect();
          const shown = edge.width > 1 && top < edge.bottom && bottom > edge.top;
          if (overflowY !== "visible" && shown && (edge.top - top > 1 || bottom - edge.bottom > 1)) {
            cut.push(`${words} (in ${box.className})`);
            break;
          }
        }
      }
    }
    return cut;
  });
