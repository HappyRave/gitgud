import { mockIPC } from "@tauri-apps/api/mocks";
import type { Commands } from "$lib/api";

type Handlers = { [K in keyof Commands]?: (args: Commands[K]["args"]) => Commands[K]["result"] | Promise<Commands[K]["result"]> };

export interface IpcCall {
  cmd: keyof Commands;
  args: unknown;
}

const unmocked = new Set<string>();

/** The commands called without a handler since the last call, which forgets them. */
export function takeUnmocked(): string[] {
  const cmds = [...unmocked];
  unmocked.clear();
  return cmds;
}

/**
 * Answers Tauri commands from typed handlers. A handler that throws rejects the
 * invoke, like a Rust command returning Err. An unhandled command rejects too, and
 * fails the test once it ends (`setup.ts`), since the app logs such an error and goes on.
 * Events are mocked too: `emit` from `@tauri-apps/api/event` reaches `listen`ers.
 */
export function mockCommands(handlers: Handlers): IpcCall[] {
  const calls: IpcCall[] = [];
  mockIPC(
    (name, args) => {
      const cmd = name as keyof Commands;
      calls.push({ cmd, args });
      const handler = handlers[cmd] as ((a: unknown) => unknown) | undefined;
      if (!handler) {
        unmocked.add(cmd);
        throw new Error(`unmocked command: ${cmd}`);
      }
      return handler(args);
    },
    { shouldMockEvents: true },
  );
  return calls;
}
