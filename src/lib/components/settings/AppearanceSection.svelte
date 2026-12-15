<script lang="ts">
  import {
    prefs,
    setDensity,
    setDiffLayout,
    setTheme,
    TEXT_SIZES,
    toggleIgnoreWhitespace,
    type Density,
    type DiffLayout,
    type ThemeMode,
  } from "$lib/prefs.svelte";
  import { setTextSize } from "$lib/textSize";
</script>

<h3>Appearance &amp; Diff</h3>
<div class="prefs">
  <label>
    <span>Theme</span>
    <select value={prefs.theme} onchange={(e) => setTheme(e.currentTarget.value as ThemeMode)}>
      <option value="system">System</option>
      <option value="light">Light</option>
      <option value="dark">Dark</option>
    </select>
  </label>
  <label title="Ctrl+= and Ctrl+- step through these, Ctrl+0 goes back to 100 %">
    <span>Text size</span>
    <select value={prefs.textSize} onchange={(e) => setTextSize(Number(e.currentTarget.value))}>
      {#each TEXT_SIZES as s (s)}<option value={s}>{s} %</option>{/each}
    </select>
  </label>
  <label>
    <span>Density</span>
    <select value={prefs.density} onchange={(e) => setDensity(e.currentTarget.value as Density)}>
      <option value="standard">Standard (24px)</option>
      <option value="compact">Compact (20px)</option>
    </select>
  </label>
  <label>
    <span>Diff layout</span>
    <select value={prefs.diffLayout} onchange={(e) => setDiffLayout(e.currentTarget.value as DiffLayout)}>
      <option value="auto">Auto (split at ≥1400px)</option>
      <option value="unified">Unified</option>
      <option value="split">Side by side</option>
    </select>
  </label>
  <label class="chk">
    <input type="checkbox" checked={prefs.ignoreWhitespace} onchange={toggleIgnoreWhitespace} />
    <span>Ignore whitespace changes in diffs</span>
  </label>
</div>
