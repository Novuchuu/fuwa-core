import {
  hubCommandsEnabled,
  hubInboxDelete,
  hubInboxList,
  hubInboxReject,
  hubReadToday,
  hubWriteToday,
} from '../native';
import type { HubApplyResult, HubCommand, HubHandlerMap, TodayFile } from './types';
import { commandFromBody, parseTodayFile, recordApplied, wasApplied } from './today';
import { parseHubCommand } from './validate';

const SEEN_KEEP = 500;
const POLL_MS = 1500;

type SeenStore = {
  ids: string[];
};

function readSeen(): SeenStore {
  try {
    const raw = localStorage.getItem('fuwa-hub-seen');
    if (!raw) return { ids: [] };
    const o = JSON.parse(raw) as SeenStore;
    return { ids: Array.isArray(o.ids) ? o.ids.filter((x) => typeof x === 'string') : [] };
  } catch {
    return { ids: [] };
  }
}

function writeSeen(ids: string[]): void {
  localStorage.setItem('fuwa-hub-seen', JSON.stringify({ ids: ids.slice(-SEEN_KEEP) }));
}

export type HubDispatchOpts = {
  app: 'focus' | 'plan' | 'note' | 'cards';
  handlers: HubHandlerMap;
  /** Build the app's today summary after each successful apply. */
  buildToday: () => TodayFile;
  /** Optional: persist state after apply. */
  onApplied?: (cmd: HubCommand, result: HubApplyResult) => void | Promise<void>;
  isVisible?: () => boolean;
};

let timer: ReturnType<typeof setInterval> | undefined;

export function stopHubInbox(): void {
  if (timer) clearInterval(timer);
  timer = undefined;
}

async function finishApply(
  cmd: HubCommand,
  result: HubApplyResult,
  opts: HubDispatchOpts,
  seen: string[],
): Promise<string[]> {
  const todayRaw = await hubReadToday(opts.app);
  const today = parseTodayFile(todayRaw) ?? opts.buildToday();
  const next = recordApplied(today, cmd.id, result);
  await hubWriteToday(opts.app, JSON.stringify(next));
  if (result.ok) {
    await opts.onApplied?.(cmd, result);
    if (!seen.includes(cmd.id)) seen.push(cmd.id);
  }
  return seen;
}

export async function processHubInboxOnce(opts: HubDispatchOpts): Promise<void> {
  if (!(await hubCommandsEnabled())) return;
  const files = await hubInboxList(opts.app);
  let seen = readSeen().ids;
  for (const f of files) {
    const cmd = commandFromBody(f.body);
    if (!cmd) {
      await hubInboxReject(opts.app, f.name, f.body, 'invalid command');
      continue;
    }
    if (cmd.app !== opts.app) {
      await hubInboxReject(opts.app, f.name, f.body, 'app mismatch');
      continue;
    }
    if (seen.includes(cmd.id) || wasApplied(parseTodayFile(await hubReadToday(opts.app)), cmd.id)) {
      await hubInboxDelete(opts.app, f.name);
      continue;
    }
    const parsed = parseHubCommand(cmd);
    if (!parsed) {
      await hubInboxReject(opts.app, f.name, f.body, 'validation failed');
      continue;
    }
    const entityHandlers = opts.handlers[parsed.entity];
    const fn = entityHandlers?.[parsed.op];
    if (!fn) {
      await hubInboxReject(opts.app, f.name, f.body, `unknown ${parsed.entity}/${parsed.op}`);
      continue;
    }
    try {
      const result = await fn(parsed);
      seen = await finishApply(parsed, result, opts, seen);
      if (!result.ok) {
        await hubInboxReject(opts.app, f.name, f.body, result.err ?? 'apply failed');
        continue;
      }
      await hubInboxDelete(opts.app, f.name);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      await hubInboxReject(opts.app, f.name, f.body, msg);
    }
  }
  writeSeen(seen);
}

export function startHubInbox(opts: HubDispatchOpts): void {
  stopHubInbox();
  const visible = opts.isVisible ?? (() => typeof document !== 'undefined' && document.visibilityState !== 'hidden');
  const tick = () => {
    if (!visible()) return;
    void processHubInboxOnce(opts);
  };
  void processHubInboxOnce(opts);
  timer = setInterval(tick, POLL_MS);
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', tick);
    window.addEventListener('focus', tick);
  }
}