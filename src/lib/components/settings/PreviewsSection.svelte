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
  <p class="hint">Object count, excluding nested prefabs. Larger files require “Open in 3D”. 0: always ask.</p>
  <label>
    <span>Texture size in 3D</span>
    <select value={prefs.textureMax} aria-label="Texture size in 3D" onchange={(e) => setTextureMax(Number(e.currentTarget.value) as TextureMax)}>
      {#each TEXTURE_MAXES as m (m)}
        <option value={m}>{m === 0 ? "Native" : `${m} px`}</option>
      {/each}
    </select>
  </label>
  <p class="hint">Larger textures are downscaled to reduce load time and GPU memory.</p>
</div>
