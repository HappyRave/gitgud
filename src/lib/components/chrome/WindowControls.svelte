<script lang="ts">
  import { closeWindow, isWindowMaximized, minimizeWindow, toggleMaximizeWindow } from "$lib/api";
  import Icon from "./Icon.svelte";

  let maximized = $state(false);
  let inFlight = false;
  let pending = false;
  let resizeRaf = 0;

  const sync = () => {
    if (inFlight) {
      pending = true;
      return;
    }
    inFlight = true;
    isWindowMaximized()
      .then((m) => (maximized = m))
      .catch((err) => console.error("window state:", err))
      .finally(() => {
        inFlight = false;
        if (pending) {
          pending = false;
          sync();
        }
      });
  };

  function onResize() {
    if (resizeRaf) {
      return;
    }
    resizeRaf = requestAnimationFrame(() => {
      resizeRaf = 0;
      sync();
    });
  }

  $effect(() => {
    sync();
    return () => {
      cancelAnimationFrame(resizeRaf);
      resizeRaf = 0;
    };
  });

  const fail = (err: unknown) => console.error("window:", err);
</script>

<svelte:window onresize={onResize} />

<div class="caption">
  <button type="button" class="bare" aria-label="Minimize" onclick={() => minimizeWindow().catch(fail)}>
    <Icon name="minimize" />
  </button>
  <button
    type="button"
    class="bare"
    aria-label={maximized ? "Restore" : "Maximize"}
    onclick={() => toggleMaximizeWindow().then(sync).catch(fail)}
  >
    <Icon name={maximized ? "restore" : "maximize"} />
  </button>
  <button type="button" class="bare close" aria-label="Close" onclick={() => closeWindow().catch(fail)}>
    <Icon name="closeWindow" />
  </button>
</div>

<style>
  .caption {
    display: flex;
    flex: none;
    align-self: stretch;
    margin: 0 -10px 0 6px;
  }
  /* Windows' own caption button width, icon on the bar's centre. */
  button {
    width: 46px;
    display: grid;
    place-items: center;
    color: var(--fg);
    border-radius: 0;
  }
  button:hover {
    background: var(--hover);
  }
  .close:hover {
    background: #c42b1c;
    color: #fff;
  }
</style>
