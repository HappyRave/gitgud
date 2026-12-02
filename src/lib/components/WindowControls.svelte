<script lang="ts">
  import { closeWindow, isWindowMaximized, minimizeWindow, toggleMaximizeWindow } from "$lib/api";
  import Icon from "./Icon.svelte";

  let maximized = $state(false);

  const sync = () =>
    isWindowMaximized()
      .then((m) => (maximized = m))
      .catch((err) => console.error("window state:", err));

  $effect(() => {
    sync();
  });

  const fail = (err: unknown) => console.error("window:", err);
</script>

<svelte:window onresize={sync} />

<div class="caption">
  <button type="button" class="bare" aria-label="Minimize" onclick={() => minimizeWindow().catch(fail)}>
    <Icon name="remove" />
  </button>
  <button
    type="button"
    class="bare"
    aria-label={maximized ? "Restore" : "Maximize"}
    onclick={() => toggleMaximizeWindow().catch(fail)}
  >
    <Icon name={maximized ? "restore" : "maximize"} />
  </button>
  <button type="button" class="bare close" aria-label="Close" onclick={() => closeWindow().catch(fail)}>
    <Icon name="close" />
  </button>
</div>

<style>
  .caption {
    display: flex;
    align-self: stretch;
    margin: -4px -10px 0 6px;
  }
  /* Windows' own caption button width; full-height hover, icon centred on the strip's content row
     below its 4 px top padding. */
  button {
    width: 46px;
    display: grid;
    place-items: center;
    padding-top: 4px;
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
