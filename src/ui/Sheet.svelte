<script lang="ts">
  import type { Snippet } from 'svelte';
  import { backStep } from '../back.svelte';

  /*
   * A sheet that slides up from the bottom over a dimmed screen. Closes on Back, a tap on the dim, Escape, or a
   * downward swipe on its handle.
   *
   *   <Sheet open={!!picked} onclose={() => (picked = null)} label="Walmart">…</Sheet>
   */
  let { open, onclose, label = '', children, tall = false }: { open: boolean; onclose: () => void; label?: string; children: Snippet; tall?: boolean } = $props();
  backStep(() => open, () => onclose());

  let drag = $state(0);
  let startY: number | null = null;
  function down(e: PointerEvent) {
    startY = e.clientY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (startY !== null) drag = Math.max(0, e.clientY - startY);
  }
  function up() {
    if (drag > 90) onclose();
    drag = 0;
    startY = null;
  }
  function key(e: KeyboardEvent) {
    if (open && e.key === 'Escape') {
      e.preventDefault();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={key} />

{#if open}
  <div class="dim" role="presentation" onclick={onclose}></div>
  <div class="sheet" class:tall role="dialog" aria-modal="true" aria-label={label} style:transform={drag ? `translateY(${drag}px)` : undefined}>
    <div class="grab" role="presentation" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}><span></span></div>
    <div class="body">{@render children()}</div>
  </div>
{/if}

<style>
  .dim { position: fixed; inset: 0; z-index: 40; background: rgba(59, 55, 68, 0.35); animation: fade 0.18s ease-out; }
  .sheet { position: fixed; left: 0; right: 0; bottom: 0; z-index: 41; max-height: 86vh; display: flex; flex-direction: column; margin: 0 auto; max-width: 560px; background: var(--card-solid, var(--card, #fbf8f4)); border-radius: 24px 24px 0 0; box-shadow: 0 -10px 30px rgba(59, 55, 68, 0.18); animation: up 0.22s cubic-bezier(0.2, 0.8, 0.3, 1); padding-bottom: env(safe-area-inset-bottom, 0px); }
  .sheet.tall { height: 86vh; }
  .grab { display: flex; justify-content: center; padding: 10px 0 6px; touch-action: none; cursor: grab; }
  .grab span { width: 40px; height: 5px; border-radius: 3px; background: var(--rule-strong, #d9d2dd); }
  .body { overflow-y: auto; overscroll-behavior: contain; padding: 4px 18px 22px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes up { from { transform: translateY(40px); opacity: 0.4; } }
  @media (prefers-reduced-motion: reduce) { .dim, .sheet { animation: none; } }
</style>
