<script lang="ts">
  import { asset, resolve } from "$app/paths";
  import { REPO_URL, type Release } from "$lib/release";

  let { active, latest }: { active: "home" | "changelog"; latest: Release } = $props();
</script>

<header class="tbar">
  <a class="brand" href={resolve("/")}><img src={asset("icon.svg")} alt="" width="18" height="18" />gitgud</a>
  <nav>
    <a class="tab" class:on={active === "home"} href={resolve("/")} aria-current={active === "home" ? "page" : undefined}>Home</a>
    <a class="tab" class:on={active === "changelog"} href={resolve("/changelog")} aria-current={active === "changelog" ? "page" : undefined}>Changelog</a>
  </nav>
  <span class="sp"></span>
  <a class="l" href={REPO_URL}>GitHub</a>
  <a class="btn pri sm" href={latest.installer ?? latest.url}>Download</a>
</header>

<style>
  .tbar {
    position: sticky;
    top: 0;
    z-index: 20;
    display: flex;
    align-items: center;
    gap: 4px;
    height: var(--bar-h);
    padding: 0 10px;
    border-bottom: 1px solid var(--line);
    background: var(--bg);
    font-size: 13px;
    opacity: clamp(0, calc(var(--p) * 1.6 - 0.4), 1);
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 7px;
    font: 700 14px var(--display);
    padding: 0 12px 0 4px;
    margin-right: 6px;
    border-right: 1px solid var(--line);
    height: 22px;
  }

  nav {
    display: flex;
    gap: 2px;
  }

  .tab {
    padding: 5px 12px;
    border-radius: 6px;
    color: var(--muted);
    display: flex;
    gap: 6px;
    align-items: center;
  }

  .tab:hover {
    color: var(--fg);
  }

  .tab.on {
    background: var(--panel);
    color: var(--fg);
    box-shadow: inset 0 -2px 0 var(--l0);
  }

  .tab.on::before {
    content: "";
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--l0);
  }

  .sp {
    flex: 1;
  }

  .l {
    color: var(--muted);
    padding: 0 10px;
  }

  .l:hover {
    color: var(--fg);
  }

  @media (max-width: 480px) {
    .l {
      display: none;
    }

    .brand {
      padding-right: 8px;
      margin-right: 2px;
    }

    .tab {
      padding: 5px 8px;
    }
  }
</style>
