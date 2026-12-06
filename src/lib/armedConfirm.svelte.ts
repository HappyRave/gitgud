/**
 * Two-click destructive confirmation with automatic timeout disarming.
 * First `confirm(key)` arms `key`; a second `confirm(key)` within `timeoutMs` returns true and clears.
 */
export class ArmedConfirm<T = true> {
  value = $state<T | null>(null);
  #timer: ReturnType<typeof setTimeout> | null = null;
  readonly #timeoutMs: number;

  constructor(timeoutMs = 3000) {
    this.#timeoutMs = timeoutMs;
  }

  isArmed(key: T): boolean {
    return this.value === key;
  }

  arm(key: T) {
    this.#stopTimer();
    this.value = key;
    this.#timer = setTimeout(() => {
      this.#timer = null;
      this.value = null;
    }, this.#timeoutMs);
  }

  confirm(key: T): boolean {
    if (this.value === key) {
      this.clear();
      return true;
    }
    this.arm(key);
    return false;
  }

  clear() {
    this.#stopTimer();
    this.value = null;
  }

  #stopTimer() {
    if (this.#timer !== null) {
      clearTimeout(this.#timer);
      this.#timer = null;
    }
  }
}
