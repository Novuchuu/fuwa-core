import { describe, expect, it } from 'vitest';
import { claudeConfig, claudeStdioConfig, cursorConfig, localMcpUrl } from '../src/mcp';

describe('mcp snippets', () => {
  it('only ever names 127.0.0.1 and puts the token in a header', () => {
    const token = 'ab'.repeat(32);
    const cursor = cursorConfig(47380, token);
    const claude = claudeConfig(47380, token);
    expect(localMcpUrl(47380)).toBe('http://127.0.0.1:47380/mcp');
    expect(localMcpUrl(0)).toBeNull();
    expect(cursor).toContain('http://127.0.0.1:47380/mcp');
    expect(claude).toContain('http://127.0.0.1:47380/mcp');
    expect(cursor).toContain(`Bearer ${token}`);
    expect(claude).toContain(`Bearer ${token}`);
    expect(cursor).not.toContain('0.0.0.0');
    expect(claude).not.toContain('0.0.0.0');
    expect(cursorConfig(47380, '')).toBeNull();
    expect(claudeStdioConfig()).toContain('fuwa-mcp');
    expect(claudeStdioConfig()).not.toContain('http');
  });
});
