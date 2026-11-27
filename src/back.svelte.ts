/*
 * The phone's back gesture (and the browser's Back). Android's back goes back in the page's history, so anything
 * that should close on Back (a menu, a sheet, a page inside a tab) adds a history step while it's open:
 *
 *   backStep(() => sheetOpen, () => (sheetOpen = false));
 *
 * Back closes the newest one first. Closing it any other way (its × button, tapping outside) takes the step back
 * out again, so Back never has to be pressed twice. With nothing open, Back leaves the app as usual.
 *
 * Each step copies the page's current history state, SvelteKit's own entry number included, so its router sees
 * the same page and leaves these steps alone (its own shallow routing would try to navigate on a fresh page).
 */

type Step = { close: () => void; done: boolean };
const stack: Step[] = [];
/* History steps being taken back by the app itself; their popstate is not a Back press. */
let ignore = 0;
let pending = 0;
let listening = false;

function listen() {
  if (listening || typeof window === 'undefined') return;
  listening = true;
  addEventListener('popstate', () => {
    if (ignore > 0) {
      ignore--;
      return;
    }
    const top = stack.pop();
    if (top) {
      top.done = true;
      top.close();
    }
  });
}

/** Take back the history steps of things that closed on their own, all at once. */
function unwind() {
  const n = pending;
  pending = 0;
  if (!n) return;
  ignore++;
  history.go(-n);
}

/** Add a history step for something now open. Returns the function that removes it when it closes another way. */
export function pushStep(close: () => void): () => void {
  listen();
  const step: Step = { close, done: false };
  stack.push(step);
  history.pushState({ ...(history.state ?? {}), fuwa: stack.length }, '');
  return () => {
    if (step.done) return;
    step.done = true;
    const i = stack.indexOf(step);
    if (i >= 0) stack.splice(i, 1);
    pending++;
    queueMicrotask(unwind);
  };
}

/** For components: while `open()` is true, Back runs `close`. Call during component setup. */
export function backStep(open: () => boolean, close: () => void): void {
  $effect(() => {
    if (!open()) return;
    return pushStep(close);
  });
}
