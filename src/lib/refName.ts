/** Whether `name` is a branch or tag name git accepts (the rules of `git check-ref-format --branch`). */
export function validRefName(name: string): boolean {
  if (!name || name === "@" || name.startsWith("-") || name.startsWith("/") || name.endsWith("/")) {
    return false;
  }
  // Control characters, space, ~ ^ : ? * [ \, "..", "@{" and "//" are never allowed.
  if (/[\x00-\x20\x7f~^:?*[\\]|\.\.|@\{|\/\//.test(name)) {
    return false;
  }
  if (name.endsWith(".")) {
    return false;
  }
  return name.split("/").every((part) => !part.startsWith(".") && !part.endsWith(".lock"));
}
