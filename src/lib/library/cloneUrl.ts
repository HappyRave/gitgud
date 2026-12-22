/** The URL out of a pasted `git clone [flags] <url> [dir]` command (as Bitbucket and GitHub copy it); anything else unchanged. */
export function cloneUrlFrom(raw: string): string {
  const words = raw.trim().split(/\s+/);
  if (words[0]?.toLowerCase() !== "git" || words[1]?.toLowerCase() !== "clone") {
    return raw;
  }
  const url = words
    .slice(2)
    .map((w) => w.replace(/^["']|["']$/g, ""))
    .find((w) => !w.startsWith("-") && /[/:]/.test(w));
  return url ?? raw;
}
