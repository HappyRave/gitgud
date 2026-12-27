import type { VitalsSample } from "$lib/api";
import type { MockContext, MockHandlers } from "./mockData";

const MB = 1024 ** 2;
const EVERY = 2000;
/** Minutes ago, seconds long, CPU, MB/s down and up. */
const PAST = [
  [55, 12, 78, 0, 0],
  [41, 18, 91, 0, 0],
  [28, 236, 11, 12, 0],
  [12, 10, 9, 8, 0],
  [5, 16, 52, 0, 0],
  [2, 12, 7, 0, 5],
] as const;

export function mockVitalsHandlers(ctx: MockContext) {
  const start = Date.now();

  function sample(at: number): VitalsSample {
    const tick = Math.floor(at / EVERY);
    const noise = ((tick * 37) % 11) / 11;
    const past = PAST.find(([ago, secs]) => at >= start - ago * 60_000 && at < start - ago * 60_000 + secs * 1000);
    const busy = at > start && tick % 40 > 32;
    const [cpu, down, up] = past ? [past[2], past[3], past[4]] : busy ? [62, 9, 0.2] : [1, 0, 0];
    return {
      at,
      cpu: Math.min(100, cpu + noise * (cpu > 5 ? 14 : 2)),
      appBytes: 122 * MB,
      viewBytes: (240 + (cpu > 50 ? 460 : 0) + noise * 6) * MB,
      gitBytes: down || up ? 48 * MB : 0,
      down: down * (0.7 + noise * 0.6) * MB,
      up: up * (0.7 + noise * 0.6) * MB,
    };
  }

  return {
    vitals: ({ since }) => {
      const now = Math.floor(Date.now() / EVERY) * EVERY;
      const samples: VitalsSample[] = [];
      for (let at = Math.max(since + 1, now - 3_600_000); at <= now; at++) {
        at = Math.ceil(at / EVERY) * EVERY;
        if (at <= now) {
          samples.push(sample(at));
        }
      }
      return {
        samples,
        traffic: [
          {
            root: ctx.opened().root,
            today: { down: 2760 * MB, up: 64 * MB },
            month: { down: 19_800 * MB, up: 1210 * MB },
            most: { kind: "lfs", moved: { down: 2690 * MB, up: 0 } },
          },
          {
            root: "D:/Work/HyperDash",
            today: { down: 310 * MB, up: 0 },
            month: { down: 4100 * MB, up: 95 * MB },
            most: { kind: "pull", moved: { down: 300 * MB, up: 0 } },
          },
          { root: null, today: { down: 0, up: 0 }, month: { down: 212 * MB, up: 0 }, most: null },
        ],
      };
    },
    repo_composition: () => ({
      code: [
        { name: "C#", bytes: 2.71 * MB, files: 318 },
        { name: "ShaderLab", bytes: 0.57 * MB, files: 41 },
        { name: "HLSL", bytes: 0.37 * MB, files: 47 },
        { name: "Python", bytes: 0.11 * MB, files: 4 },
        { name: "Shell", bytes: 0.04 * MB, files: 2 },
      ],
      kinds: [
        { name: "Textures", bytes: 1761 * MB, files: 1204 },
        { name: "Models", bytes: 625 * MB, files: 211 },
        { name: "Audio", bytes: 317 * MB, files: 94 },
        { name: "Scenes and prefabs", bytes: 174 * MB, files: 388 },
        { name: "Other", bytes: 88 * MB, files: 3895 },
        { name: "Code", bytes: 3.8 * MB, files: 412 },
      ],
      lfsFiles: 1509,
      missing: 0,
    }),
    repo_disk_space: async () => {
      await new Promise((done) => setTimeout(done, 1500));
      return {
        ignored: [
          { path: "Library", bytes: 11_400 * MB },
          { path: "Builds", bytes: 2150 * MB },
          { path: "Temp", bytes: 96 * MB },
          { path: "Logs", bytes: 4 * MB },
          { path: "obj", bytes: 2 * MB },
        ],
        looseBytes: 3 * MB,
        gitBytes: 5200 * MB,
        unread: 0,
      };
    },
  } satisfies MockHandlers;
}
