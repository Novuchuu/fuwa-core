import { hubWriteCommand } from '../native';
import type { HubApp, HubCommand, HubEntity, HubOp } from './types';
import { newCommandId, newEntityId } from './validate';

export type WriteOpts = {
  app: HubApp;
  op: HubOp;
  entity: HubEntity;
  fields?: Record<string, unknown>;
  eid?: string;
  base?: { mod?: number };
  id?: string;
  ts?: number;
};

/** Hub-side: enqueue a command (atomic on disk). */
export async function writeHubCommand(opts: WriteOpts): Promise<{ ok: true; id: string; eid: string } | { ok: false; err: string }> {
  const id = opts.id ?? newCommandId();
  const ts = opts.ts ?? Date.now();
  const eid = opts.eid ?? (opts.op === 'add' ? newEntityId() : '');
  if (!eid && opts.op === 'add') return { ok: false, err: 'missing eid' };
  const cmd: HubCommand = {
    v: 1,
    id,
    ts,
    from: 'fuwa-hub',
    app: opts.app,
    op: opts.op,
    entity: opts.entity,
    ...(eid ? { eid } : {}),
    ...(opts.fields ? { fields: opts.fields } : {}),
    ...(opts.base ? { base: opts.base } : {}),
  };
  const body = JSON.stringify(cmd);
  const name = `${ts}-${id}.json`;
  const ok = await hubWriteCommand(opts.app, name, body);
  if (!ok) return { ok: false, err: 'could not write command' };
  return { ok: true, id, eid: eid || opts.eid || '' };
}