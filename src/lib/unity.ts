const UNITY_YAML_EXTS = ["unity", "prefab", "asset", "mat", "anim", "controller", "overridecontroller"];

export function isUnityYaml(path: string): boolean {
  const dot = path.lastIndexOf(".");
  if (dot < 0) {
    return false;
  }
  return UNITY_YAML_EXTS.includes(path.slice(dot + 1).toLowerCase());
}
