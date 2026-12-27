import type { VitalsSample } from "$lib/api";

export const vitalsSample = (over: Partial<VitalsSample> = {}): VitalsSample => ({
  at: Date.now(),
  cpu: 0,
  appBytes: 0,
  viewBytes: 0,
  gitBytes: 0,
  down: 0,
  up: 0,
  ...over,
});
