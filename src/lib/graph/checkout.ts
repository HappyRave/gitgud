import type { CheckoutOption } from "$lib/api";

/** The menu entry for an option, when a double-click has more than one. */
export function checkoutLabel(option: CheckoutOption): string {
  switch (option.kind) {
    case "switch":
      return `Switch to ${option.branch}`;
    case "track":
      return option.taken ? `Check out ${option.remote} as…` : `Check out ${option.remote} as ${option.local}`;
    case "fastForward":
      return `Switch to ${option.branch} and fast-forward to ${option.remote}`;
    case "detach":
      return `Check out ${option.commit.slice(0, 7)} (detached HEAD)`;
  }
}

/** What the option checks out, for the done notice and the Unity open-assets guard's range. */
export function checkoutTarget(option: CheckoutOption): { name: string; rev: string } {
  switch (option.kind) {
    case "switch":
      return { name: option.branch, rev: option.branch };
    case "track":
      return { name: option.local, rev: option.remote };
    case "fastForward":
      return { name: option.branch, rev: option.remote };
    case "detach":
      return { name: option.commit.slice(0, 7), rev: option.commit };
  }
}
