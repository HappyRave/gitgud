<script lang="ts">
  import { onMount } from "svelte";
  import {
    configGetIdentity,
    openExternalUrl,
    sshGenerate,
    sshOverview,
    sshScanHost,
    sshTest,
    sshTrustHost,
    sshUseKey,
    type HostKey,
    type SshHost,
    type SshOverview,
    type SshTest,
  } from "$lib/api";
  import { addKeyPage, freeKeyName, hostLabel, usableKeys } from "$lib/ssh";
  import Icon from "../Icon.svelte";
  import LoadingBar from "../LoadingBar.svelte";
  import { Action } from "./action.svelte";

  let {
    activeRepoId,
    onerror,
  }: {
    activeRepoId: number | null;
    onerror: (message: string | null) => void;
  } = $props();

  let ssh = $state<SshOverview | null>(null);
  let loadError = $state<string | null>(null);
  /** Per host label: the last login test, the keys tried one by one, the scanned host keys. */
  let tests = $state<Record<string, SshTest | "running">>({});
  let tries = $state<Record<string, Record<string, SshTest | "running">>>({});
  let scans = $state<Record<string, HostKey[]>>({});
  let copied = $state<string | null>(null);
  let genName = $state("");
  let genComment = $state("");
  let email = $state("");
  const defaultName = $derived(ssh ? freeKeyName(ssh.keys) : "");
  let generated = $state<string | null>(null);
  const report = (m: string | null) => onerror(m);
  const action = new Action(report);

  async function load() {
    loadError = null;
    ssh = await sshOverview(activeRepoId);
  }

  async function test(h: SshHost) {
    const label = hostLabel(h.target);
    tests[label] = "running";
    delete tries[label];
    try {
      tests[label] = await sshTest(h.target);
    } catch (err) {
      delete tests[label];
      onerror(String(err));
    }
  }

  async function tryKeys(h: SshHost) {
    const label = hostLabel(h.target);
    const keys = usableKeys(ssh?.keys ?? []);
    tries[label] = Object.fromEntries(keys.map((k) => [k.name, "running" as const]));
    await Promise.all(
      keys.map(async (k) => {
        try {
          tries[label][k.name] = await sshTest(h.target, k.name);
        } catch (err) {
          tries[label][k.name] = { ok: false, unknownHost: false, message: String(err) };
        }
      }),
    );
  }

  function useKey(h: SshHost, key: string) {
    action.run(async () => {
      await sshUseKey(h.target.host, key);
      await load();
      await test(ssh!.hosts.find((x) => hostLabel(x.target) === hostLabel(h.target)) ?? h);
    });
  }

  function trust(h: SshHost) {
    const label = hostLabel(h.target);
    action.run(async () => {
      await sshTrustHost(h.target.host, h.target.port, scans[label].map((k) => k.line));
      delete scans[label];
      await load();
      await test(h);
    });
  }

  function copy(text: string, what: string) {
    navigator.clipboard.writeText(text).then(
      () => (copied = what),
      (err) => onerror(String(err)),
    );
  }

  function generate(event: SubmitEvent) {
    event.preventDefault();
    action.run(async () => {
      const key = await sshGenerate(genName.trim() || defaultName, genComment || email);
      generated = key.name;
      await load();
      genName = "";
    });
  }

  onMount(() => {
    load().catch((err) => {
      loadError = String(err);
      onerror(loadError);
    });
    configGetIdentity(null).then(
      (id) => (email = id.userEmail ?? ""),
      (err) => console.error("git identity:", err),
    );
  });
</script>

<h3>SSH</h3>
{#if ssh}
  <dl class="diag">
    <dt>Client</dt>
    <dd><span class="mono" title={ssh.client}>{ssh.version || ssh.client}</span></dd>
    <dt>Agent</dt>
    <dd>
      {#if ssh.agent}
        Running
      {:else}
        <span class="muted">Not reachable: keys with a passphrase can't be used by gitgud</span>
      {/if}
    </dd>
    <dt>Folder</dt>
    <dd><span class="mono">{ssh.dir}</span></dd>
  </dl>

  <p class="sub">Hosts</p>
  {#if ssh.hosts.length === 0}
    <p class="ab">No SSH remotes{activeRepoId == null ? " (open a repository to see its)" : " in this repository"}, and no hosts in <span class="mono">~/.ssh/config</span>.</p>
  {/if}
  <ul class="list">
    {#each ssh.hosts as h (hostLabel(h.target))}
      {@const label = hostLabel(h.target)}
      {@const t = tests[label]}
      {@const tried = tries[label]}
      <li>
        <div class="line">
          <span class="mono strong">{label}</span>
          {#each h.remotes as r (r)}<span class="badge">{r}</span>{/each}
          {#if !h.known}<span class="badge warn" title="Not in known_hosts yet">new host</span>{/if}
          <span class="grow"></span>
          <button type="button" disabled={t === "running"} onclick={() => test(h)}>{t === "running" ? "Testing…" : "Test"}</button>
        </div>
        <div class="note">
          {#if h.keys.length}
            Offers {h.keys.join(", ")}{h.configured ? " (from ~/.ssh/config)" : ""}
          {:else}
            <span class="warn-ink">Offers no key from {ssh.dir}: ssh only tries default names like id_ed25519</span>
          {/if}
        </div>
        {#if t && t !== "running"}
          <div class="flag" class:bad={!t.ok} class:good={t.ok}>
            <span><Icon name={t.ok ? "check" : "close"} /></span><span class="msg">{t.message || (t.ok ? "Logged in" : "Failed")}</span>
          </div>
          {#if t.unknownHost}
            {#if scans[label]}
              <div class="scan">
                <span>Is this {h.target.host}? Compare with the fingerprints your host publishes:</span>
                {#each scans[label] as k (k.line)}
                  <span class="mono">{k.kind} {k.fingerprint}</span>
                {/each}
                <div class="line">
                  <button type="button" class="pri" disabled={action.running} onclick={() => trust(h)}>Trust and add to known_hosts</button>
                  <button type="button" onclick={() => delete scans[label]}>Cancel</button>
                </div>
              </div>
            {:else}
              <button
                type="button"
                class="inl"
                disabled={action.running}
                onclick={() =>
                  action.run(async () => {
                    scans[label] = await sshScanHost(h.target.host, h.target.port);
                  })}
                >Check host key…</button
              >
            {/if}
          {:else if !t.ok && !tried}
            <button type="button" class="inl" disabled={!usableKeys(ssh.keys).length} onclick={() => tryKeys(h)}>Try each key</button>
          {/if}
        {/if}
        {#if tried}
          <ul class="tries">
            {#each Object.entries(tried) as [name, r] (name)}
              <li>
                <span class="mono">{name}</span>
                {#if r === "running"}
                  <span class="muted">testing…</span>
                {:else if r.ok}
                  <span class="ok"><Icon name="check" /> works</span>
                  {#if h.keys[0] !== name || !h.configured}
                    <button type="button" class="pri" disabled={action.running} onclick={() => useKey(h, name)}>Use for {h.target.host}</button>
                  {/if}
                {:else}
                  <span class="muted" title={r.message}><Icon name="close" /> {r.unknownHost ? "unknown host" : "rejected"}</span>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </li>
    {/each}
  </ul>

  <p class="sub">Keys</p>
  <ul class="list">
    {#each ssh.keys as k (k.name)}
      <li class:fresh={generated === k.name}>
        <div class="line">
          <span class="mono strong">{k.name}</span>
          <span class="badge">{k.kind}</span>
          {#if k.passphrase}<span class="badge" class:warn={!k.loaded} title="Encrypted: usable only through the agent">passphrase</span>{/if}
          {#if k.loaded}<span class="badge">in agent</span>{/if}
          <span class="grow"></span>
          <button type="button" onclick={() => copy(k.publicKey, k.name)}>{copied === k.name ? "Copied" : "Copy public key"}</button>
        </div>
        <div class="note"><span class="mono">{k.fingerprint}</span>{k.comment ? ` · ${k.comment}` : ""}</div>
        {#if generated === k.name}
          <div class="note">
            Paste the public key in your host's settings:
            {#each [...new Set(ssh.hosts.map((h) => addKeyPage(h.target.host)).concat(addKeyPage("github.com"), addKeyPage("bitbucket.org")))] as page (page)}
              {#if page}<button type="button" class="link" onclick={() => openExternalUrl(page).catch((err) => onerror(String(err)))}>{new URL(page).host} <Icon name="external" /></button>{/if}
            {/each}
          </div>
        {/if}
      </li>
    {:else}
      <li class="ab">No key pairs in {ssh.dir}.</li>
    {/each}
  </ul>

  <form class="line gen" onsubmit={generate}>
    <input type="text" class="mono" aria-label="New key name" placeholder={defaultName || "file name"} bind:value={genName} spellcheck="false" />
    <input type="text" class="grow" aria-label="New key comment" placeholder={email || "comment (your email)"} bind:value={genComment} />
    <button type="submit" disabled={action.running || !(genName.trim() || defaultName)}>Generate ed25519 key</button>
  </form>
  <p class="ab">New keys have no passphrase, so gitgud can use them without an agent.</p>
  {#if action.running || Object.values(tests).some((v) => v === "running")}
    <LoadingBar label={action.running ? "Working on SSH setup…" : "Testing SSH connection…"} />
  {/if}
{:else if loadError}
  <p class="err" role="alert">{loadError}</p>
{:else}
  <div aria-busy="true" aria-label="Reading SSH setup">
    <dl class="diag">
      <dt>Client</dt>
      <dd><span class="mono"><span class="skel" style:width="180px"></span></span></dd>
      <dt>Agent</dt>
      <dd><span class="skel" style:width="60px"></span></dd>
      <dt>Folder</dt>
      <dd><span class="mono"><span class="skel" style:width="200px"></span></span></dd>
    </dl>
    {#each ["Hosts", "Keys"] as sub (sub)}
      <p class="sub">{sub}</p>
      <ul class="list">
        {#each [0, 1] as i (i)}
          <li>
            <div class="line">
              <span class="skel" style:width="140px"></span>
              <span class="grow"></span>
              <span class="skel btn" style:width={sub === "Hosts" ? "44px" : "112px"}></span>
            </div>
            <div class="note">
              {#if sub === "Keys"}
                <span class="mono"><span class="skel" style:width="60%"></span></span>
              {:else}
                <span class="skel" style:width="60%"></span>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/each}
    <div class="line gen">
      <span class="skel field" style:width="120px"></span>
      <span class="skel field grow"></span>
      <span class="skel btn" style:width="150px"></span>
    </div>
    <p class="ab"><span class="skel" style:width="320px"></span></p>
  </div>
{/if}

<style>
  .sub {
    margin: 12px 0 6px;
    font: 600 10.5px var(--mono);
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 6px;
  }
  .list > li:not(.ab) {
    display: grid;
    gap: 4px;
    padding: 7px 8px;
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .list > li.fresh {
    border-color: var(--l0);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .strong {
    font-weight: 600;
  }
  .note,
  .muted {
    font-size: 11px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .warn-ink {
    color: var(--warn-ink);
  }
  .flag {
    font-size: 11.5px;
    align-items: flex-start;
  }
  .flag.good {
    background: var(--add);
    color: var(--add-ink);
  }
  .msg {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .scan {
    display: grid;
    gap: 4px;
    font-size: 11.5px;
  }
  .tries {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 3px;
    font-size: 11.5px;
  }
  .tries li {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  button {
    height: 24px;
    font-size: 11.5px;
  }
  .inl {
    justify-self: start;
  }
  .link {
    all: unset;
    cursor: pointer;
    color: var(--l0);
    margin-left: 6px;
  }
  .link:hover {
    text-decoration: underline;
  }
  .gen {
    margin-top: 10px;
  }
</style>
