/*
 * Tap and hold, the same in every Fuwa app. Tap a thing to open it; press and hold it for a menu of quick
 * actions (HoldMenu.svelte shows it, right next to the thing, with a small buzz). On a computer, right-click
 * opens the same menu. On Android the menu opens just before the phone's own long-press would.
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

/** The open menu: its items, where the held thing is on screen, and when it opened (ms). */
export const held = $state<{ menu: { items: HoldItem[]; label: string; rect: DOMRect; node: HTMLElement; at: number } | null }>({ menu: null });

export function closeHold(): void {
  held.menu = null;
}

/*
 * A little shorter than Android's own long-press (400 ms on most phones), so the app's menu opens first. When
 * Android's comes anyway, it's a `contextmenu` event, which opens the same menu (or is ignored if it's open).
 */
const HOLD_MS = 380;
const SLOP = 10;
/* Just after a menu opens, the finger is still on the screen: its lift (a click) or Android's own long-press (a
 * contextmenu) lands on the dimmed backdrop and must not close the menu straight away. */
const SETTLE_MS = 600;

/** The menu opened a moment ago, so a click or contextmenu now is the same finger, not a new tap. */
export function justOpened(): boolean {
  return !!held.menu && Date.now() - held.menu.at < SETTLE_MS;
}

export function openHold(node: HTMLElement, opts: PressOpts): void {
  const items = opts.items?.() ?? [];
  if (!items.length) return;
  tick();
  held.menu = { items, label: opts.label ?? 'Actions', rect: node.getBoundingClientRect(), node, at: Date.now() };
}

/* After a hold the finger lifts; the click that makes lands wherever it is (the backdrop, by now), so the next
 * click anywhere is swallowed. */
function swallowNextClick() {
  const stop = (e: Event) => {
    e.stopPropagation();
    e.preventDefault();
  };
  addEventListener('click', stop, { capture: true, once: true });
  setTimeout(() => removeEventListener('click', stop, { capture: true }), SETTLE_MS);
}

/*
 * Why both pointer and touch events: on Android the web view sends `pointercancel` as soon as it thinks the
 * finger might be starting a long-press or a scroll, even though the finger is still down and still. Touch events
 * keep coming until the finger really lifts, so a finger is followed by those; a mouse or pen by pointer events.
 */
export function press(node: HTMLElement, initial: PressOpts) {
  let opts = initial;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let start: { x: number; y: number } | null = null;
  /* The hold went through (the menu opened) and the finger hasn't lifted yet. */
  let fired = false;
  /* A hold or a scroll: the click the finger's lift makes is not a tap. */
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
  function fire() {
    timer = null;
    node.classList.remove('pressing');
    fired = true;
    swallow = true;
    openHold(node, opts);
  }
  /* A finger or the mouse went down here: start counting (once, whichever event says so first). */
  function begin(x: number, y: number) {
    swallow = false;
    fired = false;
    if (timer) clearTimeout(timer);
    start = { x, y };
    if (!opts.items) return;
    node.classList.add('pressing');
    timer = setTimeout(fire, HOLD_MS);
  }
  /* Moved too far: it's a scroll, not a hold or a tap. */
  function moved(x: number, y: number) {
    if (start && !fired && Math.hypot(x - start.x, y - start.y) > SLOP) {
      stop();
      swallow = true;
    }
  }
  /* The finger or button lifted. */
  function lifted() {
    stop();
    if (fired) swallowNextClick();
    fired = false;
    /* A click may still come for this press: let it be swallowed, then forget. */
    setTimeout(() => (swallow = false), 400);
  }

  function down(e: PointerEvent) {
    if (e.pointerType === 'touch' || !e.isPrimary || !mine(e) || e.button !== 0) return;
    begin(e.clientX, e.clientY);
  }
  function move(e: PointerEvent) {
    if (e.pointerType !== 'touch') moved(e.clientX, e.clientY);
  }
  function up(e: PointerEvent) {
    if (e.pointerType !== 'touch') lifted();
  }
  function tStart(e: TouchEvent) {
    if (e.touches.length !== 1) return stop();
    if (!mine(e)) return;
    begin(e.touches[0].clientX, e.touches[0].clientY);
  }
  function tMove(e: TouchEvent) {
    /* Once the menu is open, the finger mustn't scroll the page underneath. */
    if (fired && e.cancelable) e.preventDefault();
    const t = e.touches[0];
    if (t) moved(t.clientX, t.clientY);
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
  /* Right-click on a computer; Android's own long-press on a phone. Never the browser's menu. */
  function context(e: MouseEvent) {
    if (!mine(e) || !opts.items) return;
    e.preventDefault();
    if (fired || held.menu) return;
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

  const on: [string, EventListener, AddEventListenerOptions?][] = [
    ['pointerdown', down as EventListener],
    ['pointermove', move as EventListener],
    ['pointerup', up as EventListener],
    ['pointercancel', up as EventListener],
    ['touchstart', tStart as EventListener, { passive: true }],
    ['touchmove', tMove as EventListener, { passive: false }],
    ['touchend', lifted],
    ['touchcancel', lifted],
    ['click', click as EventListener],
    ['contextmenu', context as EventListener],
    ['keydown', key as EventListener]
  ];
  for (const [t, f, o] of on) node.addEventListener(t, f, o);
  return {
    update(o: PressOpts) {
      opts = o;
    },
    destroy() {
      stop();
      for (const [t, f] of on) node.removeEventListener(t, f);
    }
  };
}
