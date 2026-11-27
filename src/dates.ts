/*
 * Days as plain local dates ("2026-11-27"), the way the Fuwa apps store them: no time zones in the data, so a
 * day stays the same day wherever the phone is.
 */

export type Day = string;

const pad = (n: number) => String(n).padStart(2, '0');

/** The local date of a moment. */
export function dayOf(d: Date | number = new Date()): Day {
  const x = typeof d === 'number' ? new Date(d) : d;
  return `${x.getFullYear()}-${pad(x.getMonth() + 1)}-${pad(x.getDate())}`;
}

export const today = (): Day => dayOf(new Date());

/** Midnight at the start of a day, local time. */
export function dateOf(day: Day): Date {
  const [y, m, d] = day.split('-').map(Number);
  return new Date(y, m - 1, d);
}

export function addDays(day: Day, n: number): Day {
  const d = dateOf(day);
  d.setDate(d.getDate() + n);
  return dayOf(d);
}

export function addMonths(day: Day, n: number): Day {
  const d = dateOf(day);
  const want = d.getDate();
  d.setDate(1);
  d.setMonth(d.getMonth() + n);
  const last = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  d.setDate(Math.min(want, last));
  return dayOf(d);
}

/** Whole days from a to b (b later: positive). */
export function daysBetween(a: Day, b: Day): number {
  return Math.round((dateOf(b).getTime() - dateOf(a).getTime()) / 86_400_000);
}

export const isDay = (s: unknown): s is Day => typeof s === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(s) && !Number.isNaN(dateOf(s).getTime());

/** "HH:MM" → minutes since midnight. */
export function minutesOf(hm: string): number {
  const [h, m] = hm.split(':').map(Number);
  return h * 60 + m;
}
export const hmOf = (min: number): string => `${pad(Math.floor(min / 60) % 24)}:${pad(min % 60)}`;
export const isHm = (s: unknown): s is string => typeof s === 'string' && /^([01]\d|2[0-3]):[0-5]\d$/.test(s);

/** "1:00 PM", "11:59 PM"; `short` drops ":00" ("1 PM"). */
export function clock(hm: string, short = false): string {
  const min = minutesOf(hm);
  const h = Math.floor(min / 60), m = min % 60;
  const h12 = h % 12 === 0 ? 12 : h % 12;
  const ap = h < 12 ? 'AM' : 'PM';
  return short && m === 0 ? `${h12} ${ap}` : `${h12}:${pad(m)} ${ap}`;
}

/** The first day of the week holding `day` (weekStart 0 = Sunday, 1 = Monday). */
export function weekStartOf(day: Day, weekStart: 0 | 1 = 0): Day {
  const d = dateOf(day);
  const back = (d.getDay() - weekStart + 7) % 7;
  return addDays(day, -back);
}

const WD = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MO = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const MONTH = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
export const weekdayShort = (day: Day) => WD[dateOf(day).getDay()];
export const monthShort = (day: Day) => MO[dateOf(day).getMonth()];
export const monthLong = (day: Day) => MONTH[dateOf(day).getMonth()];
export const dateNum = (day: Day) => dateOf(day).getDate();
