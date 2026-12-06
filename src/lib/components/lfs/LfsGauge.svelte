<script lang="ts">
  import type { Part } from "$lib/api";
  import { gauge } from "$lib/lfs/partial";

  let {
    parts,
    total,
    freeable = 0,
    thin = false,
  }: {
    parts: Record<Part, { bytes: number }>;
    total: number;
    freeable?: number;
    thin?: boolean;
  } = $props();
</script>

<div class="g" class:thin>
  {#each gauge(parts, total, freeable) as piece (piece.part)}
    <i class={piece.part} style:width="{piece.pct}%"></i>
  {/each}
</div>

<style>
  .g {
    height: 8px;
    border-radius: 4px;
    background: var(--lfs-cloud);
    box-shadow: inset 0 0 0 1px var(--line);
    overflow: hidden;
    display: flex;
  }
  .g.thin {
    height: 5px;
  }
  .g i {
    display: block;
    height: 100%;
  }
  i.scenes {
    background: var(--lfs-scenes);
  }
  i.always {
    background: var(--lfs-always);
  }
  i.kept {
    background: var(--lfs-kept);
  }
  i.shapes {
    background: var(--lfs-shapes);
  }
  i.cloud {
    background: var(--lfs-cloud);
  }
  i.freeable {
    background: repeating-linear-gradient(135deg, var(--muted) 0 2px, transparent 2px 5px);
  }
</style>
