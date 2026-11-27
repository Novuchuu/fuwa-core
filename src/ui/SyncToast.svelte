<script lang="ts">
  import type { Sync } from '../sync.svelte';

  /*
   * The line that drops down from the top when a sync brings something ("Synced with Pixel 8 · 2 new items").
   * Stays about four seconds; a tap sends it away sooner. Nothing shows when a sync brings nothing.
   */
  let { s }: { s: Sync } = $props();
  const STAY = 4200;
  let shown = $state<{ from: string; text: string; at: number } | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let lastAt = 0;

  $effect(() => {
    const c = s.sync.came;
    if (!c || c.at === lastAt) return;
    lastAt = c.at;
    shown = { ...c };
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => (shown = null), STAY);
  });
  $effect(() => () => {
    if (timer) clearTimeout(timer);
  });
</script>

{#if shown}
  <div class="toast" role="status" aria-live="polite">
    <button type="button" onclick={() => (shown = null)} aria-label="Synced with {shown.from}: {shown.text}. Tap to close.">
      <b>Synced with {shown.from}</b><span>{shown.text}</span>
    </button>
  </div>
{/if}

<style>
  .toast { position: fixed; top: calc(10px + env(safe-area-inset-top, 0px)); left: 0; right: 0; z-index: 80; display: flex; justify-content: center; pointer-events: none; animation: drop 0.25s ease-out; }
  button { pointer-events: auto; display: flex; flex-direction: column; align-items: flex-start; gap: 2px; padding: 10px 16px; border: 0; border-radius: 16px; background: var(--ink, #3b3744); color: var(--card-solid, var(--card, #fbf8f4)); font: inherit; text-align: left; box-shadow: 0 8px 24px rgba(59, 55, 68, 0.25); cursor: pointer; }
  b { font-size: 14px; }
  span { font-size: 12px; opacity: 0.85; }
  @keyframes drop { from { transform: translateY(-20px); opacity: 0; } }
</style>
