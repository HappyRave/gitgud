<script lang="ts">
  import { asset } from "$app/paths";

  let { name, alt }: { name: string; alt: string } = $props();

  const src = (theme: "dark" | "light") => asset(`shots/${name}-${theme}.png` as Parameters<typeof asset>[0]);
</script>

<picture>
  <source media="(prefers-color-scheme: light)" srcset={src("light")} />
  <img class="shot" src={src("dark")} {alt} loading="lazy" decoding="async" />
</picture>

<style>
  .shot {
    display: block;
    width: 100%;
    height: auto;
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--panel);
  }
</style>
