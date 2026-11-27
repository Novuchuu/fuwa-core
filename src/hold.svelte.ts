/*
 * Tap and hold, the same in every Fuwa app. Tap a thing to open it; press and hold it for a menu of quick
 * actions (HoldMenu.svelte shows it, right next to the thing, with a small buzz). On a computer, right-click
 * opens the same menu.
 *
 *   <div use:press={{ tap: () => open(item), items: () => [{ icon: '✎', label: 'Edit', run: … }] }}>
 *
 * Every choice in a hold menu must also be somewhere on screen (the details page), so nothing depends on
 * holding: screen readers and keyboards use those. Enter or Space taps; the context-menu key (or Shift+F10)
 * opens the menu.
 *
 * Things inside other pressable things (a due row inside a shift) answer for themselves: the outer one ignores
 * presses that start on an inner one, or on a button inside it. A finger that moves (scrolling) is never a tap or a hold.
 */
import { tick } from './native';

export interface HoldItem {
  icon: string;
  label: string;
  danger?: boolean;
  run: () => void;
}

export interface PressOpts {
  tap?: () => void;
  items?: () => HoldItem[];
  /** Name of the menu, for screen readers. */
  label?: string;
}

/** The open menu: its items, and where the held thing is on screen. */
export const held = $state<{ menu: { items: HoldItem[]; label: string; rect: DOMRect; node: HTMLElement } | null }>({ menu: null });

export function closeHold(): void {
  held.menu = null;
}

const HOLD_MS = 430;
const SLOP = 10;

export function openHold(node: HTMLElement, opts: PressOpts): void {
  const items = opts.items?.() ?? [];
  if (!items.length) return;
  tick();
  held.menu = { items, label: opts.label ?? 'Actions', rect: node.getBoundingClientRect(), node };
}

export function press(node: HTMLElement, initial: PressOpts) {
  let opts = initial;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let start: { x: number; y: number } | null = null;
  /* A hold opened the menu: the click the finger's lift makes is not a tap. */
  let swallow = false;
  node.dataset.press = '';
  node.classList.add('pressable');

  /* Presses on an inner pressable, or on a button inside (a tick-off circle), are theirs, not this one's. */
  const mine = (e: Event) => {
    const t = e.target as Element | null;
    if (t?.closest?.('[data-press]') !== node) return false;
    const ctl = t.closest('button, a, input, textarea, select, label');
    return !ctl || ctl === node || !node.contains(ctl);
  };
  const stop = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    start = null;
    node.classList.remove('pressing');
  };

  function down(e: PointerEvent) {
    if (!mine(e) || e.button !== 0) return;
    swallow = false;
    start = { x: e.clientX, y: e.clientY };
    if (!opts.items) return;
    node.classList.add('pressing');
    timer = setTimeout(() => {
      timer = null;
      node.classList.remove('pressing');
      swallow = true;
      openHold(node, opts);
    }, HOLD_MS);
  }
  function move(e: PointerEvent) {
    if (start && Math.hypot(e.clientX - start.x, e.clientY - start.y) > SLOP) {
      stop();
      swallow = true;
    }
  }
  function click(e: MouseEvent) {
    if (!mine(e)) return;
    if (swallow) {
      swallow = false;
      e.preventDefault();
      return;
    }
    opts.tap?.();
  }
  function context(e: MouseEvent) {
    if (!mine(e) || !opts.items) return;
    e.preventDefault();
    stop();
    swallow = true;
    openHold(node, opts);
  }
  function key(e: KeyboardEvent) {
    if (e.target !== node) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      opts.tap?.();
    } else if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      e.preventDefault();
      openHold(node, opts);
    }
  }
  /* Once the finger lifts, a click may still come: let it be swallowed, then forget. */
  const up = () => {
    stop();
    setTimeout(() => (swallow = false), 400);
  };

  node.addEventListener('pointerdown', down);
  node.addEventListener('pointermove', move);
  node.addEventListener('pointerup', up);
  node.addEventListener('pointercancel', up);
  node.addEventListener('pointerleave', stop);
  node.addEventListener('click', click);
  node.addEventListener('contextmenu', context);
  node.addEventListener('keydown', key);
  return {
    update(o: PressOpts) {
      opts = o;
    },
    destroy() {
      stop();
      node.removeEventListener('pointerdown', down);
      node.removeEventListener('pointermove', move);
      node.removeEventListener('pointerup', up);
      node.removeEventListener('pointercancel', up);
      node.removeEventListener('pointerleave', stop);
      node.removeEventListener('click', click);
      node.removeEventListener('contextmenu', context);
      node.removeEventListener('keydown', key);
    }
  };
}
