export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (c) => {
    switch (c) {
      case "&":
        return "&amp;";
      case "<":
        return "&lt;";
      case ">":
        return "&gt;";
      case '"':
        return "&quot;";
      case "'":
        return "&#39;";
      default:
        return c;
    }
  });
}

export function isSafeUrl(href: string | null | undefined): boolean {
  if (!href) {
    return false;
  }
  const trimmed = href.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) {
    return false;
  }
  return /^https?:\/\//i.test(trimmed) || /^\/(?!\/)/.test(trimmed) || trimmed.startsWith("#");
}

type InlineParser = { parser: { parseInline(tokens: unknown[]): string } };

/** `marked` renderer that escapes raw HTML and drops non-http(s)/relative URLs. */
export const safeMarkdownRenderer = {
  html({ text }: { text: string }) {
    return escapeHtml(text);
  },
  link(this: InlineParser, { href, title, tokens }: { href: string; title?: string | null; tokens: unknown[] }) {
    const label = this.parser.parseInline(tokens);
    if (!isSafeUrl(href)) {
      return label;
    }
    const titleAttr = title ? ` title="${escapeHtml(title)}"` : "";
    return `<a href="${escapeHtml(href.trim())}"${titleAttr}>${label}</a>`;
  },
  image({ href, title, text }: { href: string; title?: string | null; text: string }) {
    if (!isSafeUrl(href)) {
      return escapeHtml(text);
    }
    const titleAttr = title ? ` title="${escapeHtml(title)}"` : "";
    return `<img src="${escapeHtml(href.trim())}" alt="${escapeHtml(text)}"${titleAttr}>`;
  },
};
