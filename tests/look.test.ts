// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { contrast, fixReadable, partner, tokens } from '../src/look/themes';
import { SKINS } from '../src/look/skins';

const css = readFileSync(fileURLToPath(new URL('../src/look/tokens.css', import.meta.url)), 'utf8');

/** The tokens one block of tokens.css sets: "bouquet" is the plain :root block. */
function block(id: string): Record<string, string> {
  const sel = id === 'bouquet' ? ':root{' : `:root[data-skin="${id}"]{`;
  const start = css.indexOf(sel);
  expect(start, `tokens.css has a block for ${id}`).toBeGreaterThan(-1);
  const body = css.slice(start + sel.length, css.indexOf('\n}', start));
  const out: Record<string, string> = {};
  for (const m of body.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/(--[a-z0-9-]+):([^;]+);/g)) out[m[1]] = m[2].trim();
  return out;
}

const made = tokens({ bg: '#f1f2f5', card: '#fbfbfd', accent: '#4c7d67', mark: '#6b5a9c' });
const colourTokens = Object.keys(made).filter((k) => k !== '--soft');

describe('built-in themes', () => {
  for (const s of SKINS) {
    it(`${s.id} sets every colour token and reads well`, () => {
      const t = { ...block('bouquet'), ...block(s.id) };
      for (const k of colourTokens) expect(t[k], `${s.id} ${k}`).toBeTruthy();
      const card = t['--card-solid'];
      expect(contrast(t['--ink'], card)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(t['--ink-soft'], card)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(t['--danger'], card)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(t['--accent'], card)).toBeGreaterThanOrEqual(3);
    });
  }
  it('fuwa-core screens get --soft in every theme', () => {
    expect(block('bouquet')['--soft']).toBe('var(--ink-soft)');
  });
});

describe('tokens() for a theme someone made', () => {
  const picks = [
    { bg: '#fbf3ea', card: '#fffaf4', accent: '#f0d060', mark: '#f8e0a0' },
    { bg: '#15171b', card: '#202329', accent: '#2f6f8f', mark: '#55507f' },
    { bg: '#1d1726', card: '#2a2133', accent: '#cf5f84', mark: '#c0b1f0' }
  ];
  for (const p of picks) {
    it(`${p.card} / ${p.accent}: text and the delete red can be read`, () => {
      const t = tokens(fixReadable(p));
      expect(contrast(t['--ink'], p.card)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(t['--soft'], p.card)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(t['--danger'], p.card)).toBeGreaterThanOrEqual(4.5);
      expect(t['--soft']).toBe(t['--ink-soft']);
    });
  }
  it('a light theme gets a dark partner', () => {
    expect(partner({ bg: '#f1f2f5', card: '#fbfbfd', accent: '#4c7d67', mark: '#6b5a9c' }).dark).toBe(true);
  });
});
