/** A commit message as the commit box shows it: the summary line, then the body under it. */
export interface MessageParts {
  summary: string;
  /** The newlines between the two, kept as they came. */
  gap: string;
  body: string;
}

/** Where hosts start cutting a summary. */
export const SUMMARY_MAX = 72;

export function splitMessage(text: string): MessageParts {
  const clean = text.replace(/\r\n?/g, "\n");
  const summary = clean.split("\n", 1)[0];
  const body = clean.slice(summary.length).replace(/^\n+/, "");
  return { summary, gap: clean.slice(summary.length, clean.length - body.length) || "\n\n", body };
}

export function joinMessage({ summary, gap, body }: MessageParts): string {
  return body ? summary + gap + body : summary;
}
