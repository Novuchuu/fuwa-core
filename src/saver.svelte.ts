/*
 * Saving an app's data: one JSON text, written in batches. Every change calls `save()`; the write happens a
 * moment later (several quick changes become one write), and `saveNow()` writes at once (before a sync, when the
 * app goes to the background).
 *
 * In the app the data is a file in the app's private folder (fuwa_core::state: never half-written). In a plain
 * browser it is localStorage, so `npm run dev` and the web version keep their data too.
 */
import { inApp, loadStateFile, saveStateFile } from './native';

export interface Saver {
  /** Read the saved text (null on a first start). Throws if it's there but can't be read. */
  load(): Promise<string | null>;
  /** Note a change: written shortly. */
  save(): void;
  /** Write now. False if it couldn't be written (no space, say). */
  saveNow(): Promise<boolean>;
  /** Be told after each change (for syncing soon after). Returns a function that stops. */
  onChange(f: () => void): () => void;
  /** The last write's outcome: `failed` when it couldn't be written, `room` the space left (bytes, or null). */
  readonly status: { failed: boolean; room: number | null; at: number };
}

export function createSaver(opts: { key: string; serialize: () => string; delay?: number }): Saver {
  const delay = opts.delay ?? 400;
  const status = $state({ failed: false, room: null as number | null, at: 0 });
  const hooks = new Set<() => void>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  let writing: Promise<boolean> | null = null;
  let again = false;

  async function write(): Promise<boolean> {
    const text = opts.serialize();
    if (inApp()) {
      const r = await saveStateFile(text);
      status.failed = !r.ok;
      status.room = r.room;
    } else {
      try {
        localStorage.setItem(opts.key, text);
        status.failed = false;
      } catch {
        status.failed = true;
      }
    }
    if (!status.failed) status.at = Date.now();
    return !status.failed;
  }

  /* One write at a time; a change during a write gets one more write after it. */
  async function run(): Promise<boolean> {
    if (writing) {
      again = true;
      return writing;
    }
    writing = (async () => {
      let ok = await write();
      while (again) {
        again = false;
        ok = await write();
      }
      return ok;
    })();
    try {
      return await writing;
    } finally {
      writing = null;
    }
  }

  return {
    status,
    async load() {
      if (inApp()) return loadStateFile();
      try {
        return localStorage.getItem(opts.key);
      } catch {
        return null;
      }
    },
    save() {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        run();
      }, delay);
      for (const f of hooks) {
        try {
          f();
        } catch {
          /* a listener's trouble isn't the save's */
        }
      }
    },
    async saveNow() {
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      return run();
    },
    onChange(f) {
      hooks.add(f);
      return () => hooks.delete(f);
    }
  };
}
