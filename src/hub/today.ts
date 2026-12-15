import type { HubApp, HubApplyResult, TodayApplied, TodayFile } from './types';
import { parseHubCommand } from './validate';

export const APPLIED_KEEP = 50;

export function parseTodayFile(raw: string | null | undefined): TodayFile | null {
  if (!raw?.trim()) return null;
  try {
    const o = JSON.parse(raw) as TodayFile;
    if (!o || typeof o !== 'object') return null;
    return o;
  } catch {
    return null;
  }
}

export function recordApplied(today: TodayFile, cmdId: string, result: HubApplyResult): TodayFile {
  const row: TodayApplied = {
    id: cmdId,
    ok: result.ok,
    ...(result.eid ? { eid: result.eid } : {}),
    ...(result.err ? { err: result.err } : {}),
  };
  const prev = Array.isArray(today.applied) ? today.applied.filter((a) => a && a.id !== cmdId) : [];
  const applied = [...prev, row].slice(-APPLIED_KEEP);
  return { ...today, applied, updatedAt: Date.now() };
}

export function wasApplied(today: TodayFile | null, cmdId: string): boolean {
  if (!today?.applied?.length) return false;
  return today.applied.some((a) => a?.id === cmdId);
}

/** Merge incoming command JSON with validation for tests and the dispatcher. */
export function commandFromBody(body: string): ReturnType<typeof parseHubCommand> {
  try {
    return parseHubCommand(JSON.parse(body));
  } catch {
    return null;
  }
}

export function todayPathLabel(app: HubApp): string {
  return `${app}.json`;
}