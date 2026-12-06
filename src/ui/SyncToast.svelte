<script lang="ts">
  import type { Sync } from '../sync.svelte';

  /*
   * The line that drops down from the top when a sync brings something ("Synced with Pixel 8 · 2 new items").
   * Stays a few seconds; a tap sends it away sooner. A large sync also offers Undo, and that one stays a little longer.
   * Nothing shows when a sync brings nothing.
   */
  let { s }: { s: Sync } = $props();
  const STAY = 4200;
  const STAY_UNDO = 8000;
  let shown = $state<{ from: string; text: string; at: number } | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let lastAt = 0;

  $effect(() => {
    const c = s.sync.came;
    if (!c || c.at === lastAt) return;
    lastAt = c.at;
    shown = { ...c };
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => (shown = null), s.sync.undo ? STAY_UNDO : STAY);
  });
  $effect(() => () => {
    if (timer) clearTimeout(timer);
  });
</script>

{#if shown}
  <div class="toast" role="status" aria-live="polite">
    <div class="bubble">
      <button type="button" class="main" onclick={() => (shown = null)} aria-label="Synced with {shown.from}: {shown.text}. Tap to close.">
        <b>{shown.text === 'Undone' ? 'Sync undone' : `Synced with ${shown.from}`}</b><span>{shown.text === 'Undone' ? `Back to before the sync with ${shown.from}` : shown.text}</span>
      </button>
      {#if s.sync.undo}
        <button type="button" class="undo" onclick={() => { s.undoSync(); shown = null; }}>Undo</button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .toast { position: fixed; top: calc(10px + env(safe-area-inset-top, 0px)); left: 12px; right: 12px; z-index: 80; display: flex; justify-content: center; pointer-events: none; animation: drop 0.25s ease-out; }
  .bubble { pointer-events: auto; display: flex; align-items: center; gap: 8px; max-width: min(420px, 100%); padding: 4px 4px 4px 0; border-radius: 16px; background: var(--ink, #3b3744); color: var(--card-solid, var(--card, #fbf8f4)); box-shadow: 0 8px 24px color-mix(in srgb, var(--ink, #3b3744) 35%, transparent); }
  .main { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; padding: 8px 8px 8px 16px; border: 0; background: transparent; color: inherit; font: inherit; text-align: left; cursor: pointer; min-width: 0; }
  b { font-size: 14px; }
  span { font-size: 12px; opacity: 0.85; }
  .undo { flex: none; height: 36px; padding: 0 14px; border: 0; border-radius: 12px; background: var(--accent, #8cc4a8); color: var(--accent-ink, #132019); font: inherit; font-size: 13px; font-weight: 800; cursor: pointer; }
  @keyframes drop { from { transform: translateY(-20px); opacity: 0; } }
</style>
