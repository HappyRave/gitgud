<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { ArmedConfirm } from "$lib/armedConfirm.svelte";
  import type { MenuContent } from "$lib/menu";
  import { repoTab } from "$lib/repo/context";
  import { proposalMenu, unreadableMenu } from "$lib/repo/rowMenus";
  import { toggleSet } from "$lib/util";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let { onmenu }: { onmenu: (event: MouseEvent, content: MenuContent) => void } = $props();

  const { session, nav, actions, menus, extras } = repoTab();

  const busy = $derived(session.busy);
  const proposals = $derived(extras.activeProposals);
  const unreadable = $derived(extras.unreadableProposals);
  const selected = $derived(nav.detail?.kind === "proposal" ? nav.detail.id : null);

  const picked = new SvelteSet<string>();
  let anchor: string | null = null;
  $effect(() => {
    const valid = new Set(proposals.map((p) => p.id));
    untrack(() => {
      for (const id of picked) {
        if (!valid.has(id)) {
          picked.delete(id);
        }
      }
      if (anchor && !valid.has(anchor)) {
        anchor = null;
      }
    });
  });
  const pickedIds = $derived(proposals.filter((p) => picked.has(p.id)).map((p) => p.id));
  /** Which reject or remove button waits for its second click; an unreadable proposal's by its id. */
  const armed = new ArmedConfirm<string>();
  onDestroy(() => armed.clear());

  function pick(event: MouseEvent, id: string) {
    armed.clear();
    const ctrl = event.ctrlKey || event.metaKey;
    if (!ctrl && !event.shiftKey) {
      picked.clear();
      anchor = id;
      nav.selectProposalFromDrawer(id);
      return;
    }
    if (picked.size === 0 && selected) {
      picked.add(selected);
    }
    const start = anchor ?? selected;
    const from = proposals.findIndex((p) => p.id === start);
    const to = proposals.findIndex((p) => p.id === id);
    if (event.shiftKey && from >= 0 && to >= 0) {
      if (!ctrl) {
        picked.clear();
      }
      for (const p of proposals.slice(Math.min(from, to), Math.max(from, to) + 1)) {
        picked.add(p.id);
      }
      return;
    }
    toggleSet(picked, id);
    anchor = id;
  }

  function reject(kind: "picked" | "all") {
    if (!armed.confirm(kind)) {
      return;
    }
    const ids = kind === "all" ? proposals.map((p) => p.id) : pickedIds;
    picked.clear();
    actions.rejectProposals(ids);
  }

  function onKey(event: KeyboardEvent, id: string) {
    if (event.key === "Delete" && !busy) {
      event.preventDefault();
      if (pickedIds.length === 0) {
        picked.add(id);
      }
      reject("picked");
    }
  }
</script>

{#if proposals.length + unreadable.length > 0}
  <section aria-label="Inbox">
    <h3>
      Inbox <span class="ct">{proposals.length + unreadable.length}</span>
      {#if proposals.length > 0}
        {#if pickedIds.length > 0}
          <button
            type="button"
            class="sact hact"
            class:armed={armed.isArmed("picked")}
            disabled={busy}
            title="Reject the selected proposals"
            onclick={() => reject("picked")}>{armed.isArmed("picked") ? `Reject ${pickedIds.length}?` : `Reject ${pickedIds.length}`}</button
          >
        {:else}
          <button
            type="button"
            class="sact hact"
            class:armed={armed.isArmed("all")}
            disabled={busy}
            title={armed.isArmed("all") ? "Click again to reject every proposal in the Inbox" : "Reject every proposal in the Inbox"}
            onclick={() => reject("all")}>{armed.isArmed("all") ? `Reject ${proposals.length}?` : "Clear"}</button
          >
        {/if}
      {/if}
    </h3>
    <ul>
      {#each proposals as proposal (proposal.id)}
        {@const subject = proposal.message.split(/\r?\n/, 1)[0] ?? proposal.message}
        {@const sel = picked.size > 0 ? picked.has(proposal.id) : proposal.id === selected}
        <li>
          <button
            class="it"
            class:sel
            aria-current={proposal.id === selected ? "true" : undefined}
            aria-pressed={picked.size > 0 ? sel : undefined}
            title="{subject} · {proposal.agent} · Ctrl/Shift-click to select several, Del to reject"
            onmousedown={(e) => {
              if (e.shiftKey) {
                e.preventDefault();
              }
            }}
            onclick={(e) => pick(e, proposal.id)}
            onkeydown={(e) => onKey(e, proposal.id)}
            oncontextmenu={(e) => onmenu(e, proposalMenu(menus, proposal, picked.has(proposal.id) ? pickedIds : undefined))}
          >
            <span class="ic"><Icon name="sparkle" /></span>
            <span class="nm">{subject}</span>
            {#if proposal.riskFlags.length > 0}
              <span class="r warn-ct"><Icon name="warning" />{proposal.riskFlags.length}</span>
            {:else}
              <span class="r">{proposal.agent}</span>
            {/if}
          </button>
        </li>
      {/each}
      {#each unreadable as u (u.id)}
        <li oncontextmenu={(e) => onmenu(e, unreadableMenu(menus, u))}>
          <div class="it" title="Damaged, or written by a newer gitgud: {u.reason}">
            <span class="ic warn-ct"><Icon name="warning" /></span>
            <span class="nm">Unreadable proposal</span>
            <button
              type="button"
              class="sact"
              class:armed={armed.isArmed(u.id)}
              disabled={busy}
              title={armed.isArmed(u.id) ? "Click again to delete it for good" : "Delete this proposal"}
              onclick={() => armed.confirm(u.id) && actions.removeUnreadableProposal(u.id)}>{armed.isArmed(u.id) ? "Remove?" : "Remove"}</button
            >
          </div>
        </li>
      {/each}
    </ul>
  </section>
{/if}
