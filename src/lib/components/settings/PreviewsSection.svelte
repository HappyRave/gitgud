<script lang="ts">
  import { prefs, setAuto3dLimit, setTextureMax, TEXTURE_MAXES, type TextureMax } from "$lib/prefs.svelte";
</script>

<h3>Previews</h3>
<div class="prefs">
  <label>
    <span>Open 3D automatically up to</span>
    <input
      type="number"
      min="0"
      step="500"
      value={prefs.auto3dLimit}
      aria-label="Open 3D automatically up to this many objects"
      onchange={(e) => setAuto3dLimit(+e.currentTarget.value)}
    />
  </label>
  <p class="hint">
    Objects in the scene or prefab file itself (nested prefabs not counted). Bigger ones open on a card with “Open in 3D”; 0
    asks every time.
  </p>
  <label>
    <span>Texture size in 3D</span>
    <select value={prefs.textureMax} aria-label="Texture size in 3D" onchange={(e) => setTextureMax(Number(e.currentTarget.value) as TextureMax)}>
      {#each TEXTURE_MAXES as m (m)}
        <option value={m}>{m === 0 ? "Native" : `${m} px`}</option>
      {/each}
    </select>
  </label>
  <p class="hint">Bigger textures are shrunk before they reach the 3D view: faster to load and lighter on the GPU.</p>
</div>
