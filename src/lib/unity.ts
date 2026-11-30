const UNITY_YAML_EXTS = ["unity", "prefab", "asset", "mat", "anim", "controller", "overridecontroller"];

export function isUnityYaml(path: string): boolean {
  const dot = path.lastIndexOf(".");
  if (dot < 0) {
    return false;
  }
  return UNITY_YAML_EXTS.includes(path.slice(dot + 1).toLowerCase());
}

/**
 * Matches repo paths against simple `.gitattributes` LFS patterns like `*.psd` or `Assets/*.fbx`;
 * compiled once, so build it per pattern list, not per row.
 */
export function lfsMatcher(patterns: readonly string[]): (path: string) => boolean {
  const tests = patterns.flatMap((pattern) => {
    const pat = pattern.trim().replaceAll("\\", "/").toLowerCase();
    if (!pat) {
      return [];
    }
    if (pat.startsWith("*.")) {
      const ext = pat.slice(1);
      return [(path: string) => path.endsWith(ext)];
    }
    const regex = new RegExp(
      "^" +
        pat
          .replace(/[.+^${}()|[\]\\]/g, "\\$&")
          .replaceAll("*", "[^/]*")
          .replaceAll("?", ".") +
        "$",
    );
    return pat.includes("/")
      ? [(path: string) => regex.test(path)]
      : [(path: string) => regex.test(path.slice(path.lastIndexOf("/") + 1))];
  });
  return (path) => {
    const norm = path.replaceAll("\\", "/").toLowerCase();
    return tests.some((test) => test(norm));
  };
}
