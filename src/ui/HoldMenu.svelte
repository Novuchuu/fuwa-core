<script lang="ts">
  import { held, closeHold, justOpened, type HoldItem } from '../hold.svelte';
  import { backStep } from '../back.svelte';

  /*
   * The menu a hold opens (hold.svelte.ts): a copy of the held thing lifted above a dimmed screen, the menu right
   * by it. Put one <HoldMenu /> at the top of the app. Colours come from the app's CSS variables
   * (--card, --ink, --rule, --accent-soft, --danger).
   */
  const m = $derived(held.menu);
  backStep(() => !!held.menu, closeHold);

  let menuEl = $state<HTMLElement>();
  const W = 240;
  const pos = $derived.by(() => {
    if (!m) return { top: 0, left: 0 };
    const r = m.rect;
    const h = m.items.length * 48 + 12;
    const below = r.bottom + 8 + h < innerHeight - 8;
    const top = below ? r.bottom + 8 : Math.max(8, r.top - 8 - h);
    const left = Math.max(8, Math.min(r.left + 12, innerWidth - W - 8));
    return { top, left };
  });

  function lift(el: HTMLElement) {
    const r = m!.rect;
    const g = m!.node.cloneNode(true) as HTMLElement;
    g.setAttribute('aria-hidden', 'true');
    g.removeAttribute('tabindex');
    g.classList.remove('pressing');
    g.style.cssText += `;position:fixed;left:${r.left}px;top:${r.top}px;width:${r.width}px;height:${r.height}px;margin:0;box-sizing:border-box;pointer-events:none;transform:scale(1.03);`;
    g.classList.add('heldGhost');
    el.appendChild(g);
    if (getComputedStyle(g).backgroundColor === 'rgba(0, 0, 0, 0)') g.style.background = 'var(--card-solid, var(--card))';
    return { destroy: () => g.remove() };
  }

  /* The backdrop closes the menu, but not from the finger that just opened it (its lift, or Android's long-press). */
  function backTap(e: MouseEvent) {
    e.preventDefault();
    if (!justOpened()) closeHold();
  }

  function pick(it: HoldItem) {
    closeHold();
    it.run();
  }
  function key(e: KeyboardEvent) {
    if (!m) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      closeHold();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const b = [...(menuEl?.querySelectorAll('button') ?? [])];
      const i = b.indexOf(document.activeElement as HTMLButtonElement);
      b[(i + (e.key === 'ArrowDown' ? 1 : b.length - 1)) % b.length]?.focus();
    }
  }
  $effect(() => {
    if (m) requestAnimationFrame(() => menuEl?.querySelector('button')?.focus({ preventScroll: true }));
  });
</script>

<svelte:window onkeydown={key} onresize={closeHold} />

{#if m}
  <div class="holdBack" role="presentation" onclick={backTap} oncontextmenu={backTap}>
    <div class="ghostWrap" use:lift></div>
  </div>
  <div class="holdMenu" role="menu" aria-label={m.label} bind:this={menuEl} style="top:{pos.top}px;left:{pos.left}px;width:{W}px">
    {#each m.items as it (it.label)}
      <button type="button" role="menuitem" class:danger={it.danger} onclick={() => pick(it)}><span class="hi" aria-hidden="true">{it.icon}</span>{it.label}</button>
    {/each}
  </div>
{/if}

<style>
  .holdBack { position: fixed; inset: 0; z-index: 60; background: rgba(59, 55, 68, 0.35); animation: fadeIn 0.15s ease-out; }
  .ghostWrap :global(.heldGhost) { box-shadow: 0 10px 30px rgba(59, 55, 68, 0.25); transition: transform 0.15s; }
  .holdMenu { position: fixed; z-index: 61; display: flex; flex-direction: column; padding: 6px; border-radius: 16px; background: var(--card-solid, var(--card, #fbf8f4)); box-shadow: 0 10px 30px rgba(59, 55, 68, 0.2); animation: pop 0.15s ease-out; }
  .holdMenu button { display: flex; align-items: center; gap: 12px; min-height: 46px; padding: 0 12px; border: 0; border-radius: 10px; background: none; text-align: left; font: inherit; font-size: 15px; font-weight: 700; color: var(--ink, #3b3744); cursor: pointer; }
  .holdMenu button:hover, .holdMenu button:focus-visible { background: var(--accent-soft, #f4e6ea); outline: none; }
  .holdMenu button.danger { color: var(--danger, #c0392b); }
  .hi { width: 20px; text-align: center; }
  @keyframes fadeIn { from { opacity: 0; } }
  @keyframes pop { from { opacity: 0; transform: translateY(-4px) scale(0.98); } }
  @media (prefers-reduced-motion: reduce) { .holdBack, .holdMenu { animation: none; } }
</style>
