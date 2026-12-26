/**
 * Hands over what `read` answers with, or why it failed, unless the returned function ran first.
 * An effect returns that function, so an answer to what it asked before never shows.
 */
export function whileFresh<T>(read: Promise<T>, done: (value: T) => void, failed: (err: unknown) => void): () => void {
  let fresh = true;
  read.then(
    (value) => {
      if (fresh) {
        done(value);
      }
    },
    (err) => {
      if (fresh) {
        failed(err);
      }
    },
  );
  return () => {
    fresh = false;
  };
}

/** `whileFresh`, reading only once `ms` have passed without a stop. */
export function whileFreshAfter<T>(ms: number, read: () => Promise<T>, done: (value: T) => void, failed: (err: unknown) => void): () => void {
  let stop = () => {};
  const timer = setTimeout(() => (stop = whileFresh(read(), done, failed)), ms);
  return () => {
    clearTimeout(timer);
    stop();
  };
}
