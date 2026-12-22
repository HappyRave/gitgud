<script lang="ts">
  import { glyphPieces } from "$lib/icons";
  import Icon from "./Icon.svelte";

  let { text }: { text: string } = $props();

  const pieces = $derived(glyphPieces(text));
</script>

{#each pieces as piece, i (i)}{#if "icon" in piece}<Icon name={piece.icon} />{:else}{piece.text}{/if}{/each}
