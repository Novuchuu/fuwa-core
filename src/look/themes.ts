/*
 * The Fuwa look in code (taken from Fuwa Focus 0.5.0 themes.ts). A theme is four colours: background, cards,
 * main colour and petals. Everything else the CSS uses (text, borders, soft tints, the grid shades) is worked out
 * here, and the text colour is always picked for the person, so a theme can't end up unreadable. The checks use
 * WCAG contrast ratios: 4.5 for body text, 3 for large text and coloured links/buttons.
 */

/** The four colours a theme is made of. */
export interface Four {
  bg: string;
  card: string;
  accent: string;
  mark: string;
}

export type Rgb = [number, number, number];

export const HEX = /^#[0-9a-f]{6}$/i;
export const isHex = (v: unknown): v is string => typeof v === 'string' && HEX.test(v);

export function rgb(hex: string): Rgb {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}
export function hex([r, g, b]: Rgb): string {
  const c = (v: number) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, '0');
  return '#' + c(r) + c(g) + c(b);
}
/** Mix two colours: t = 0 gives a, 1 gives b. */
export const mix = (a: string, b: string, t: number): string => {
  const x = rgb(a);
  const y = rgb(b);
  return hex([x[0] + (y[0] - x[0]) * t, x[1] + (y[1] - x[1]) * t, x[2] + (y[2] - x[2]) * t]);
};

export function luminance(h: string): number {
  const f = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const [r, g, b] = rgb(h);
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
}
export function contrast(a: string, b: string): number {
  const x = luminance(a);
  const y = luminance(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
export const isDark = (h: string): boolean => luminance(h) < 0.2;

/* HSL, for nudging a colour lighter or darker while keeping its hue. */
function toHsl(h: string): [number, number, number] {
  const [r, g, b] = rgb(h).map((v) => v / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const hue = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [hue / 6, s, l];
}
function fromHsl([h, s, l]: [number, number, number]): string {
  if (s === 0) return hex([l * 255, l * 255, l * 255]);
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const f = (t: number) => {
    if (t < 0) t += 1;
    if (t > 1) t -= 1;
    if (t < 1 / 6) return p + (q - p) * 6 * t;
    if (t < 1 / 2) return q;
    if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
    return p;
  };
  return hex([f(h + 1 / 3) * 255, f(h) * 255, f(h - 1 / 3) * 255]);
}
export function withLightness(h: string, l: number): string {
  const [hh, s] = toHsl(h);
  return fromHsl([hh, s, Math.max(0, Math.min(1, l))]);
}

/** The text colour for a card: near-black ink on light cards, near-white on dark ones, tinted by the main colour. */
export function inkFor(card: string, accent: string): { ink: string; soft: string } {
  const dark = isDark(card);
  const ink = mix(dark ? '#f3f2f8' : '#24232e', accent, 0.06);
  const soft = mix(ink, card, dark ? 0.3 : 0.32);
  return { ink, soft };
}

/**
 * Move a colour lighter or darker until it reads against `on` (ratio `min`), keeping its hue. Returns the
 * colour unchanged when it already does.
 */
export function readableOn(color: string, on: string, min = 3): string {
  if (contrast(color, on) >= min) return color;
  const [, , l0] = toHsl(color);
  const goDarker = !isDark(on);
  for (let i = 1; i <= 40; i++) {
    const c = withLightness(color, goDarker ? l0 - i * 0.02 : l0 + i * 0.02);
    if (contrast(c, on) >= min) return c;
  }
  return goDarker ? '#222222' : '#eeeeee';
}

/** What isn't readable yet: the main colour as text or buttons on the cards, and the petals colour. */
export function problems(t: Four): ('accent' | 'mark')[] {
  const out: ('accent' | 'mark')[] = [];
  if (contrast(t.accent, t.card) < 3) out.push('accent');
  if (contrast(t.mark, t.card) < 3) out.push('mark');
  return out;
}

/** "Make it readable": nudge whatever fails, keeping the hues. */
export function fixReadable<T extends Four>(t: T): T {
  return { ...t, accent: readableOn(t.accent, t.card), mark: readableOn(t.mark, t.card) };
}

/** The full set of CSS tokens app.css uses, worked out from the four colours. */
export function tokens(t: Four): Record<string, string> {
  const dark = isDark(t.card);
  const { ink, soft } = inkFor(t.card, t.accent);
  const accentInk = contrast('#ffffff', t.accent) >= contrast('#1a1a22', t.accent) ? '#ffffff' : '#1a1a22';
  const tint = (amt: number) => mix(t.card, t.accent, amt);
  return {
    '--bg': `radial-gradient(900px 600px at 15% 0%,${mix(t.bg, dark ? '#000000' : '#ffffff', 0.35)} 0%,transparent 60%),${t.bg}`,
    '--card': t.card + 'dd',
    '--card-solid': t.card,
    '--ink': ink,
    '--ink-soft': soft,
    '--rule': mix(t.card, ink, dark ? 0.16 : 0.13),
    '--accent': t.accent,
    '--accent-ink': accentInk,
    '--accent-soft': tint(dark ? 0.24 : 0.16),
    '--mark': t.mark,
    '--line': mix(t.accent, t.card, 0.35),
    '--leaf': tint(dark ? 0.3 : 0.22),
    '--petal': mix(t.card, dark ? '#000000' : '#ffffff', 0.4),
    '--g0': mix(t.card, ink, dark ? 0.1 : 0.08),
    '--g1': tint(0.25),
    '--g2': tint(0.55),
    '--g3': t.accent,
    /* For fuwa-core's shared screens (Sheet, Sync page, hold menu): a stronger border, the red for deleting,
     * and --soft, the older name of --ink-soft. */
    '--rule-strong': mix(t.card, ink, dark ? 0.28 : 0.24),
    '--danger': readableOn(dark ? '#e8877c' : '#b4534a', t.card, 4.5),
    '--soft': soft
  };
}

/** A matching dark theme for a light one (or a light one for a dark one): "make one for me". */
export function partner(t: Four): Four & { dark: boolean } {
  const goingDark = !isDark(t.card);
  if (goingDark) {
    const bg = mix(withLightness(t.accent, 0.08), '#121318', 0.6);
    const card = mix(withLightness(t.accent, 0.13), '#1d1f25', 0.6);
    return { bg, card, accent: readableOn(withLightness(t.accent, 0.68), card), mark: readableOn(withLightness(t.mark, 0.78), card), dark: true };
  }
  const bg = mix(withLightness(t.accent, 0.95), '#f4f3f6', 0.5);
  const card = mix(withLightness(t.accent, 0.985), '#fbfbfd', 0.5);
  return { bg, card, accent: readableOn(withLightness(t.accent, 0.38), card), mark: readableOn(withLightness(t.mark, 0.4), card), dark: false };
}

/** Swatches offered in the maker, per colour role. Anything else can be picked with the colour picker. */
export const SWATCHES = {
  bg: ['#f1f2f5', '#fbf3ea', '#eef3ea', '#f6eef4', '#e9eef6', '#15171b', '#1d1726'],
  card: ['#fbfbfd', '#fffaf4', '#f7f1fb', '#ffffff', '#202329', '#2a2133'],
  accent: ['#4c7d67', '#c4673d', '#6a6596', '#3a7fc0', '#cf5f84', '#2f8f62', '#8cc4a8'],
  mark: ['#6b5a9c', '#8a4f9c', '#9a4f67', '#2f6f8f', '#c0b1f0']
} as const;

/**
 * Colours from a picture: the picture is shrunk to 48×48 and its pixels grouped by colour. The lightest common
 * colour becomes the background (or the darkest, for a dark picture), the most colourful one the main colour,
 * and the next colourful one, of a different hue, the petals colour.
 */
export function paletteFrom(pixels: Uint8ClampedArray): Four {
  const buckets = new Map<string, { n: number; r: number; g: number; b: number }>();
  for (let i = 0; i < pixels.length; i += 4) {
    if (pixels[i + 3] < 200) continue;
    const key = `${pixels[i] >> 5},${pixels[i + 1] >> 5},${pixels[i + 2] >> 5}`;
    const b = buckets.get(key) ?? { n: 0, r: 0, g: 0, b: 0 };
    b.n++;
    b.r += pixels[i];
    b.g += pixels[i + 1];
    b.b += pixels[i + 2];
    buckets.set(key, b);
  }
  const cols = [...buckets.values()]
    .filter((b) => b.n >= 3)
    .map((b) => {
      const h = hex([b.r / b.n, b.g / b.n, b.b / b.n]);
      const [hue, s, l] = toHsl(h);
      return { h, n: b.n, hue, s, l };
    })
    .sort((a, b) => b.n - a.n);
  if (!cols.length) return { bg: '#f1f2f5', card: '#fbfbfd', accent: '#4c7d67', mark: '#6b5a9c' };
  const avgL = cols.reduce((a, c) => a + c.l * c.n, 0) / cols.reduce((a, c) => a + c.n, 0);
  const darkPic = avgL < 0.35;
  const base = cols.slice(0, 8).sort((a, b) => (darkPic ? a.l - b.l : b.l - a.l))[0];
  const bg = darkPic ? withLightness(base.h, Math.min(base.l, 0.1)) : withLightness(base.h, Math.max(base.l, 0.93));
  const card = darkPic ? withLightness(base.h, 0.15) : withLightness(base.h, 0.985);
  const vivid = cols.filter((c) => c.s > 0.25 && c.l > 0.2 && c.l < 0.8).sort((a, b) => b.s * Math.sqrt(b.n) - a.s * Math.sqrt(a.n));
  const accent0 = vivid[0]?.h ?? '#4c7d67';
  const hueGap = (a: number, b: number) => Math.min(Math.abs(a - b), 1 - Math.abs(a - b));
  const second = vivid.find((c) => vivid[0] && hueGap(c.hue, vivid[0].hue) > 0.08)?.h ?? mix(accent0, darkPic ? '#ffffff' : '#000000', 0.3);
  return fixReadable({ bg, card, accent: accent0, mark: second });
}
