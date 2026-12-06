import { prefs } from "$lib/prefs.svelte";
import type { BodyLayout } from "$lib/windowFit";

export function measuredHistoryH(bodyEl: HTMLElement | null): number {
  return prefs.panes.stackHistoryHeight ?? (Math.round(bodyEl?.querySelector<HTMLElement>(".center")?.getBoundingClientRect().height || 0) || 300);
}

export function clampHistory(bodyEl: HTMLElement | null, h: number): number {
  const bodyH = bodyEl?.clientHeight || 600;
  return Math.max(80, Math.min(Math.max(80, bodyH - 160), Math.round(h)));
}

export function measuredSidebarW(bodyEl: HTMLElement | null): number {
  return prefs.panes.sidebarWidth ?? (Math.round(bodyEl?.querySelector<HTMLElement>(".side")?.getBoundingClientRect().width || 0) || 210);
}

export function measuredInspectorW(inspEl: HTMLElement | null): number {
  return prefs.panes.inspectorWidth ?? (Math.round(inspEl?.getBoundingClientRect().width || 0) || 420);
}

export function clampSidebar(bodyEl: HTMLElement | null, inspEl: HTMLElement | null, conflicted: boolean, w: number): number {
  const bodyW = bodyEl?.clientWidth || 1280;
  const inspW = conflicted ? 0 : measuredInspectorW(inspEl);
  const maxW = Math.min(440, Math.max(150, bodyW - inspW - 260));
  return Math.max(150, Math.min(maxW, Math.round(w)));
}

export function clampInspector(bodyEl: HTMLElement | null, layout: BodyLayout, w: number): number {
  const bodyW = bodyEl?.clientWidth || 1280;
  const maxW = Math.max(300, bodyW - (layout === "full" ? measuredSidebarW(bodyEl) : 0) - 260);
  return Math.max(300, Math.min(maxW, Math.round(w)));
}
