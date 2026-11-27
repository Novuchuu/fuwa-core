import { describe, it, expect } from 'vitest';
import { addDays, addMonths, clock, daysBetween, weekStartOf, isDay, isHm } from '../src/dates';

describe('dates', () => {
  it('adds days and months across edges', () => {
    expect(addDays('2026-11-30', 1)).toBe('2026-12-01');
    expect(addDays('2026-03-01', -1)).toBe('2026-02-28');
    expect(addMonths('2026-01-31', 1)).toBe('2026-02-28');
    expect(daysBetween('2026-11-26', '2026-12-04')).toBe(8);
  });
  it('formats clock times', () => {
    expect(clock('13:00')).toBe('1:00 PM');
    expect(clock('00:05')).toBe('12:05 AM');
    expect(clock('23:59')).toBe('11:59 PM');
    expect(clock('09:00', true)).toBe('9 AM');
  });
  it('finds the week start', () => {
    expect(weekStartOf('2026-11-27', 0)).toBe('2026-11-22');
    expect(weekStartOf('2026-11-27', 1)).toBe('2026-11-23');
  });
  it('checks shapes', () => {
    expect(isDay('2026-11-27')).toBe(true);
    expect(isDay('2026-11-7')).toBe(false);
    expect(isHm('23:59')).toBe(true);
    expect(isHm('24:00')).toBe(false);
  });
});
