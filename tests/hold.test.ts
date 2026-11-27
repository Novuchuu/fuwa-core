import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { closeHold, held, justOpened, press } from '../src/hold.svelte';

/* A touch event the way a phone's web view sends it (jsdom has no Touch objects). */
function touch(node: Element, type: string, x = 10, y = 10, fingers = 1) {
  const e = new Event(type, { bubbles: true, cancelable: true });
  const list = type === 'touchend' || type === 'touchcancel' ? [] : Array.from({ length: fingers }, () => ({ clientX: x, clientY: y }));
  Object.defineProperty(e, 'touches', { value: list });
  node.dispatchEvent(e);
  return e;
}
function pointer(node: Element, type: string, pointerType = 'touch') {
  const e = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0 });
  Object.assign(e, { pointerType, isPrimary: true });
  node.dispatchEvent(e);
}

describe('tap and hold', () => {
  let node: HTMLElement;
  let tapped = 0;
  let action: { destroy: () => void };
  beforeEach(() => {
    vi.useFakeTimers();
    closeHold();
    tapped = 0;
    node = document.createElement('div');
    document.body.appendChild(node);
    action = press(node, { tap: () => tapped++, items: () => [{ icon: '✎', label: 'Edit', run: () => {} }] });
  });
  afterEach(() => {
    action.destroy();
    node.remove();
    vi.useRealTimers();
  });

  it('a held finger opens the menu even when Android cancels the pointer', () => {
    touch(node, 'touchstart');
    pointer(node, 'pointerdown');
    vi.advanceTimersByTime(100);
    pointer(node, 'pointercancel');
    vi.advanceTimersByTime(300);
    expect(held.menu?.items[0].label).toBe('Edit');
    expect(justOpened()).toBe(true);
  });

  it("Android's own long-press after the menu opened doesn't open another, and the lift isn't a tap", () => {
    touch(node, 'touchstart');
    vi.advanceTimersByTime(400);
    const first = held.menu;
    const ctx = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    node.dispatchEvent(ctx);
    expect(ctx.defaultPrevented).toBe(true);
    expect(held.menu).toBe(first);
    touch(node, 'touchend');
    node.click();
    expect(tapped).toBe(0);
    vi.advanceTimersByTime(700);
    expect(justOpened()).toBe(false);
  });

  it('a contextmenu alone (a long-press the timer missed, or right-click) opens it', () => {
    node.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    expect(held.menu).not.toBeNull();
  });

  it('a quick tap is a tap', () => {
    touch(node, 'touchstart');
    vi.advanceTimersByTime(100);
    touch(node, 'touchend');
    node.click();
    expect(tapped).toBe(1);
    expect(held.menu).toBeNull();
  });

  it('a scroll is neither', () => {
    touch(node, 'touchstart', 10, 10);
    touch(node, 'touchmove', 10, 40);
    vi.advanceTimersByTime(500);
    touch(node, 'touchend');
    node.click();
    expect(held.menu).toBeNull();
    expect(tapped).toBe(0);
  });

  it('once the menu is open, the finger does not scroll the page', () => {
    touch(node, 'touchstart');
    vi.advanceTimersByTime(400);
    expect(touch(node, 'touchmove', 10, 12).defaultPrevented).toBe(true);
  });

  it('a mouse hold still works', () => {
    pointer(node, 'pointerdown', 'mouse');
    vi.advanceTimersByTime(400);
    expect(held.menu).not.toBeNull();
  });
});
