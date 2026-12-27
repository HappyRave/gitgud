<svelte:options namespace="svg" />

<script lang="ts">
  let { id, height }: { id: string; height: number } = $props();
</script>

<!-- CPU's colour steps, by height: green, amber above 50 %, orange above 85 %. -->
<linearGradient {id} gradientUnits="userSpaceOnUse" x1="0" y1={height} x2="0" y2="0">
  <stop offset=".5" stop-color="var(--l2)" />
  <stop offset=".5" stop-color="var(--l4)" />
  <stop offset=".85" stop-color="var(--l4)" />
  <stop offset=".85" stop-color="var(--l1)" />
</linearGradient>
