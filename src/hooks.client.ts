import type { HandleClientError } from "@sveltejs/kit/hooks";

/** SvelteKit shows "Internal Error" for anything that throws: hand the crash cards the real words. */
export const handleError: HandleClientError = ({ error }) => {
  console.error(error);
  return error instanceof Error ? { message: `${error.name}: ${error.message}`, stack: error.stack } : undefined;
};
