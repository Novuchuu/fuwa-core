import {
  hubCommandsEnabled,
  hubInboxDelete,
  hubInboxList,
  hubInboxReject,
  hubReadToday,
  hubSeenAdd,
  hubSeenIds,
  hubWriteToday,
} from '../native';
import type { HubApplyResult, HubCommand, HubHandlerMap, TodayFile } from './types';
import { commandFromBody, parseTodayFile, recordApplied, wasApplied } from './today';
import { parseHubCommand } from './validate';

const POLL_MS = 1500;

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
): Promise<void> {
  const todayRaw = await hubReadToday(opts.app);
  const today = parseTodayFile(todayRaw) ?? opts.buildToday();
  const next = recordApplied(today, cmd.id, result);
  await hubWriteToday(opts.app, JSON.stringify(next));
  if (result.ok) {
    await opts.onApplied?.(cmd, result);
    await hubSeenAdd(cmd.id);
  }
}

export async function processHubInboxOnce(opts: HubDispatchOpts): Promise<void> {
  if (!(await hubCommandsEnabled())) return;
  const files = await hubInboxList(opts.app);
  const seen = new Set(await hubSeenIds());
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
    if (seen.has(cmd.id) || wasApplied(parseTodayFile(await hubReadToday(opts.app)), cmd.id)) {
      await hubInboxDelete(opts.app, f.name);
      if (!seen.has(cmd.id)) await hubSeenAdd(cmd.id);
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
      await finishApply(parsed, result, opts);
      if (result.ok) seen.add(parsed.id);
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