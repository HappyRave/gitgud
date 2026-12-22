import type { MaterialView } from "$lib/api";
import { modelMaterial } from "$lib/test/fixtures";

/** A MaterialView whose properties map keys to values; `#RRGGBB` values get a swatch. */
export function material(
  props: Record<string, string>,
  keywords: string[],
  over: { shader?: string; renderQueue?: number | null } = {},
): MaterialView {
  const shader = over.shader ?? "Universal Render Pipeline/Lit";
  return {
    material: modelMaterial({ path: "Assets/M/hull.mat", shader }),
    properties: Object.entries(props).map(([key, value]) => ({
      key,
      label: key.replace(/^_/, ""),
      value,
      color: value.startsWith("#") ? [1, 1, 1, 1] : null,
      stale: false,
    })),
    keywords,
    renderQueue: over.renderQueue ?? null,
  };
}
