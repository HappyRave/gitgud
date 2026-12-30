/** Tints `words` in the text of `roots` through the `found-word` highlight (app.css), without touching the DOM. */
export function markWords(roots: HTMLElement[], words: string[]) {
  if (typeof CSS === "undefined" || !CSS.highlights) {
    return;
  }
  const ranges = roots.flatMap((root) => wordRanges(root, words));
  if (ranges.length) {
    CSS.highlights.set("found-word", new Highlight(...ranges));
  } else {
    CSS.highlights.delete("found-word");
  }
}

export function wordRanges(root: HTMLElement, words: string[]): Range[] {
  const out: Range[] = [];
  const texts = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = texts.nextNode(); node; node = texts.nextNode()) {
    const text = node.nodeValue?.toLowerCase() ?? "";
    for (const word of words) {
      if (!word) {
        continue;
      }
      for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + word.length)) {
        const range = document.createRange();
        range.setStart(node, at);
        range.setEnd(node, at + word.length);
        out.push(range);
      }
    }
  }
  return out;
}
