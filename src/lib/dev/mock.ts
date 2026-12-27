import { mockIPC } from "@tauri-apps/api/mocks";
import type { Commands } from "$lib/api";
import { createMockContext } from "./mockData";
import { mockLibraryHandlers } from "./mockLibrary";
import { mockMergeHandlers } from "./mockMerge";
import { mockRepoHandlers } from "./mockRepo";
import { mockSettingsHandlers } from "./mockSettings";
import { mockViewerHandlers } from "./mockViewers";
import { mockVitalsHandlers } from "./mockVitals";

/**
 * Dev-only fake backend so the UI can be looked at in a plain browser:
 * `pnpm dev`, then open `/?mock` (working copy) or `/?mock=merge` (a conflicted merge).
 * Shift+E on a commit opens the feature/stack history plan; any other base predicts a conflict.
 */
export function installMock(scenario: string) {
  const ctx = createMockContext(scenario);
  const handlers: {
    [K in keyof Commands]: (args: Commands[K]["args"]) => Commands[K]["result"] | Promise<Commands[K]["result"]>;
  } = {
    ...mockRepoHandlers(ctx),
    ...mockMergeHandlers(ctx),
    ...mockLibraryHandlers(ctx),
    ...mockSettingsHandlers(ctx),
    ...mockViewerHandlers(),
    ...mockVitalsHandlers(ctx),
    "plugin:dialog|open": () => null,
    "plugin:window|set_title": () => null,
    "plugin:window|is_maximized": () => false,
    "plugin:window|minimize": () => null,
    "plugin:window|toggle_maximize": () => null,
    "plugin:window|close": () => null,
  };

  mockIPC(
    (cmd, args) => {
      const handler = handlers[cmd as keyof Commands] as ((a: unknown) => unknown) | undefined;
      if (!handler) {
        throw new Error(`mock: no handler for ${cmd}`);
      }
      return handler(args);
    },
    { shouldMockEvents: true },
  );
}
