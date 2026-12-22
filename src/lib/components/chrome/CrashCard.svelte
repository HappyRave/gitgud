<script lang="ts">
  import { APP_VERSION } from "$lib/updates/version";

  let {
    title,
    text,
    where,
    error,
    reload,
    onreload,
    onclose,
  }: {
    title: string;
    text: string;
    /** What broke, for the code line and the copied details: "Op log". */
    where: string;
    error: unknown;
    /** The reload button's label. */
    reload: string;
    onreload: () => void;
    onclose?: () => void;
  } = $props();

  /** An `Error`, or what `hooks.client.ts` made of one. */
  const { message, stack } = $derived(
    error && typeof error === "object" && "message" in error ? (error as { message: string; stack?: string }) : { message: String(error), stack: undefined },
  );
  const line = $derived(message.split("\n").find((l) => l.trim())?.trim() || "Unknown error");
  let copied = $state<string | null>(null);

  function copy() {
    const details = `gitgud ${APP_VERSION}, ${where}\n${stack ?? message}`;
    navigator.clipboard.writeText(details).then(
      () => (copied = "Copied"),
      (err) => (copied = `Couldn't copy: ${err}`),
    );
  }
</script>

<div class="crash" role="alert">
  <b>{title}</b>
  <span class="text">{text}</span>
  <code>{line} · {where}</code>
  <span class="acts">
    <button type="button" class="pri" onclick={onreload}>{reload}</button>
    <button type="button" onclick={copy}>{copied ?? "Copy details"}</button>
    {#if onclose}<button type="button" onclick={onclose}>Close</button>{/if}
  </span>
</div>

<style>
  .crash {
    box-sizing: border-box;
    width: 380px;
    max-width: 100%;
    padding: 16px;
    display: grid;
    gap: 8px;
    justify-items: start;
    font: 12.5px/18px var(--body);
    user-select: text;
  }
  b {
    font: 600 15px/20px var(--display);
  }
  .text {
    color: var(--muted);
  }
  code {
    box-sizing: border-box;
    width: 100%;
    max-height: 82px;
    overflow: auto;
    padding: 5px 8px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--bg);
    color: var(--bad-ink);
    font: 11px/16px var(--mono);
    overflow-wrap: anywhere;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
