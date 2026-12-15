import { describe, expect, it } from 'vitest';
import { parseHubCommand, newCommandId } from '../src/hub/validate';
import { commandFromBody, parseTodayFile, recordApplied, wasApplied } from '../src/hub/today';

describe('hub command validate', () => {
  it('parses a note line add', () => {
    const cmd = parseHubCommand({
      v: 1,
      id: 'c-1',
      ts: 1,
      from: 'fuwa-hub',
      app: 'note',
      op: 'add',
      entity: 'line',
      eid: 'l-1',
      fields: { text: 'hello' },
    });
    expect(cmd?.op).toBe('add');
  });

  it('rejects unknown op', () => {
    expect(
      parseHubCommand({
        v: 1,
        id: 'c-1',
        ts: 1,
        from: 'fuwa-hub',
        app: 'note',
        op: 'fly',
        entity: 'line',
        eid: 'l-1',
      }),
    ).toBeNull();
  });

  it('ids are stable shape', () => {
    expect(newCommandId()).toMatch(/^c-[a-f0-9]{16}$/);
  });
});

describe('hub today helpers', () => {
  it('records applied and detects idempotency', () => {
    const base = parseTodayFile('{"app":"note","applied":[]}')!;
    const next = recordApplied(base, 'c-1', { ok: true, eid: 'l-1' });
    expect(wasApplied(next, 'c-1')).toBe(true);
    expect(next.applied?.length).toBe(1);
  });

  it('commandFromBody catches bad json', () => {
    expect(commandFromBody('not json')).toBeNull();
  });
});