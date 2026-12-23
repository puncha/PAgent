import { describe, expect, it } from 'vitest';
import * as d from '../src/dates.js';

const iso = (y, m, day) => d.dayFromParts(y, m, day);

describe('day numbers', () => {
  it('anchors the epoch at 1970-01-01 (a Thursday)', () => {
    expect(iso(1970, 1, 1)).toBe(0);
    expect(d.weekdayIndex(0)).toBe(3);
    expect(d.weekdayLabel(0)).toBe('四');
  });

  it('round-trips calendar parts', () => {
    const samples = [
      [1970, 1, 1],
      [1999, 12, 31],
      [2000, 2, 29],
      [2024, 2, 29],
      [2026, 12, 21],
      [2027, 1, 1],
      [2100, 3, 1],
    ];
    for (const [y, m, day] of samples) {
      const n = d.dayFromParts(y, m, day);
      expect(d.partsFromDay(n)).toEqual({ year: y, month: m, day });
    }
  });

  it('computes todayDay from the local calendar date', () => {
    expect(d.todayDay(new Date(2026, 11, 21, 23, 59, 59))).toBe(iso(2026, 12, 21));
    expect(d.todayDay(new Date(2026, 0, 1, 0, 0, 1))).toBe(iso(2026, 1, 1));
    expect(d.todayDay(new Date(2024, 1, 29, 12, 0, 0))).toBe(iso(2024, 2, 29));
  });

  it('adds days across month and year boundaries', () => {
    expect(d.addDays(iso(2026, 12, 31), 1)).toBe(iso(2027, 1, 1));
    expect(d.addDays(iso(2024, 2, 28), 1)).toBe(iso(2024, 2, 29));
  });

  it('adds months across year boundaries and clamps month end', () => {
    expect(d.addMonths(iso(2026, 12, 31), 1)).toBe(iso(2027, 1, 31));
    expect(d.addMonths(iso(2027, 1, 31), 1)).toBe(iso(2027, 2, 28));
    expect(d.addMonths(iso(2024, 1, 31), 1)).toBe(iso(2024, 2, 29));
    expect(d.addMonths(iso(2026, 12, 31), -1)).toBe(iso(2026, 11, 30));
    expect(d.addDays(iso(2026, 3, 1), -1)).toBe(iso(2026, 2, 28));
  });
});

describe('parseISODate / toISODate', () => {
  it('parses valid dates', () => {
    expect(d.parseISODate('2026-12-21')).toBe(iso(2026, 12, 21));
    expect(d.parseISODate('2024-02-29')).toBe(iso(2024, 2, 29));
    expect(d.parseISODate(' 2027-01-01 ')).toBe(iso(2027, 1, 1));
  });

  it('rejects malformed or impossible dates', () => {
    for (const bad of [
      '',
      '2026-2-3',
      '2026-13-01',
      '2026-00-10',
      '2026-04-31',
      '2026-02-29',
      '2025-02-29',
      '2026-12-21T00:00:00',
      'not-a-date',
      null,
      undefined,
      20261221,
      '2026/12/21',
      '0000-00-00',
      '2026-12-00',
      '2026-1-01',
      '2026-01-1',
    ]) {
      expect(d.parseISODate(bad), String(bad)).toBeNull();
    }
  });

  it('round-trips through toISODate', () => {
    expect(d.toISODate(iso(2026, 12, 21))).toBe('2026-12-21');
    expect(d.toISODate(iso(2027, 1, 1))).toBe('2027-01-01');
    expect(d.toISODate(iso(2024, 2, 29))).toBe('2024-02-29');
    expect(d.toISODate(iso(1970, 1, 1))).toBe('1970-01-01');
    expect(d.parseISODate(d.toISODate(iso(2026, 6, 15)))).toBe(iso(2026, 6, 15));
  });

  it('handles dates before the epoch without losing a day', () => {
    expect(d.toISODate(d.addDays(0, -1))).toBe('1969-12-31');
    expect(d.weekdayIndex(-1)).toBe(2);
    expect(d.parseISODate('1969-12-31')).toBe(-1);
  });
});

describe('weekdays and week starts', () => {
  it('maps weekdays Monday=0 … Sunday=6', () => {
    const monday = iso(2026, 12, 21);
    for (let i = 0; i < 7; i += 1) {
      expect(d.weekdayIndex(monday + i)).toBe(i);
    }
    expect(d.WEEKDAY_LABELS).toEqual(['一', '二', '三', '四', '五', '六', '日']);
    expect(d.weekdayLabel(iso(2026, 12, 21))).toBe('一');
    expect(d.weekdayLabel(iso(2026, 12, 27))).toBe('日');
  });

  it('finds the Monday of the week', () => {
    const monday = iso(2026, 12, 21);
    expect(d.weekStart(monday)).toBe(monday);
    expect(d.weekStart(monday + 3)).toBe(monday);
    expect(d.weekStart(monday + 6)).toBe(monday);
    // Week containing New Year 2027 starts in 2026.
    expect(d.weekStart(iso(2027, 1, 1))).toBe(iso(2026, 12, 28));
  });

  it('lists week days with and without weekends', () => {
    const start = iso(2026, 12, 21);
    expect(d.weekDays(start)).toEqual([0, 1, 2, 3, 4, 5, 6].map((i) => start + i));
    expect(d.weekDays(start, { weekends: false })).toEqual([0, 1, 2, 3, 4].map((i) => start + i));
    // Accepts any day within the week.
    expect(d.weekDays(start + 4)).toEqual([0, 1, 2, 3, 4, 5, 6].map((i) => start + i));
  });
});

describe('ISO weeks', () => {
  it('computes ordinary weeks', () => {
    expect(d.isoWeek(iso(2026, 12, 21))).toEqual({ week: 52, year: 2026 });
    expect(d.isoWeek(iso(2026, 12, 27))).toEqual({ week: 52, year: 2026 });
    expect(d.isoWeekNumber(iso(2026, 12, 21))).toBe(52);
    expect(d.isoWeek(iso(2026, 1, 1))).toEqual({ week: 1, year: 2026 });
  });

  it('handles 53-week years', () => {
    // 2026 starts on a Thursday, so it has 53 ISO weeks.
    expect(d.isoWeek(iso(2026, 12, 28))).toEqual({ week: 53, year: 2026 });
    expect(d.isoWeek(iso(2027, 1, 1))).toEqual({ week: 53, year: 2026 });
    expect(d.isoWeek(iso(2027, 1, 3))).toEqual({ week: 53, year: 2026 });
    expect(d.isoWeek(iso(2027, 1, 4))).toEqual({ week: 1, year: 2027 });
    // 2020 also starts on a Wednesday and ends on a Thursday.
    expect(d.isoWeek(iso(2020, 12, 31))).toEqual({ week: 53, year: 2020 });
    expect(d.isoWeek(iso(2021, 1, 3))).toEqual({ week: 53, year: 2020 });
    expect(d.isoWeek(iso(2021, 1, 4))).toEqual({ week: 1, year: 2021 });
  });

  it('assigns early-January days to the previous ISO year when appropriate', () => {
    // 2021-01-01 is a Friday; its ISO week belongs to 2020.
    expect(d.isoWeek(iso(2021, 1, 1))).toEqual({ week: 53, year: 2020 });
    // 2022-01-01 is a Saturday; week 52 of 2021.
    expect(d.isoWeek(iso(2022, 1, 1))).toEqual({ week: 52, year: 2021 });
    // 2023-01-01 is a Sunday; week 52 of 2022.
    expect(d.isoWeek(iso(2023, 1, 1))).toEqual({ week: 52, year: 2022 });
    // 2025-01-01 is a Wednesday; week 1 of 2025.
    expect(d.isoWeek(iso(2025, 1, 1))).toEqual({ week: 1, year: 2025 });
  });

  it('keeps week numbers consecutive across a year boundary', () => {
    const monday = iso(2026, 12, 21);
    const numbers = [];
    for (let w = 0; w < 6; w += 1) numbers.push(d.isoWeek(monday + w * 7));
    expect(numbers).toEqual([
      { week: 52, year: 2026 },
      { week: 53, year: 2026 },
      { week: 1, year: 2027 },
      { week: 2, year: 2027 },
      { week: 3, year: 2027 },
      { week: 4, year: 2027 },
    ]);
  });
});

describe('month helpers and formatting', () => {
  it('exposes year and month', () => {
    expect(d.yearOf(iso(2026, 12, 31))).toBe(2026);
    expect(d.monthOf(iso(2026, 12, 31))).toBe(12);
    expect(d.monthOf(iso(2027, 1, 1))).toBe(1);
  });

  it('compares months', () => {
    const today = iso(2026, 12, 21);
    expect(d.isSameMonth(today, iso(2026, 12, 1))).toBe(true);
    expect(d.isSameMonth(today, iso(2026, 12, 31))).toBe(true);
    expect(d.isSameMonth(today, iso(2027, 1, 1))).toBe(false);
    expect(d.isSameMonth(today, iso(2025, 12, 21))).toBe(false);
    // Same month name, different year.
    expect(d.isSameMonth(iso(2026, 12, 1), iso(2027, 12, 1))).toBe(false);
  });

  it('formats titles and keys', () => {
    expect(d.formatMonthTitle(2026, 12)).toBe('2026年12月');
    expect(d.formatMonthTitle(2027, 1)).toBe('2027年1月');
    expect(d.formatMonthKey(2026, 3)).toBe('2026-3');
  });

  it('formats days, month tags and full dates', () => {
    expect(d.dayNumberText(iso(2026, 12, 21))).toBe('21');
    expect(d.dayNumberText(iso(2026, 1, 1))).toBe('1');
    expect(d.monthTag(iso(2026, 12, 21))).toBe('');
    expect(d.monthTag(iso(2027, 1, 1))).toBe('1月');
    expect(d.monthTag(iso(2026, 12, 31))).toBe('');
    expect(d.formatMonthDay(iso(2026, 12, 21))).toBe('12月21日');
    expect(d.formatFullDate(iso(2026, 12, 21))).toBe('2026年12月21日 周一');
    expect(d.formatFullDate(iso(2027, 1, 1))).toBe('2027年1月1日 周五');
  });

  it('formats week ranges', () => {
    expect(d.formatWeekRange(iso(2026, 12, 21))).toBe('12月21日 – 27日');
    expect(d.formatWeekRange(iso(2026, 12, 23))).toBe('12月21日 – 27日');
    expect(d.formatWeekRange(iso(2026, 11, 30))).toBe('11月30日 – 12月6日');
    expect(d.formatWeekRange(iso(2025, 12, 29))).toBe('2025年12月29日 – 2026年1月4日');
  });

  it('enumerates week starts between two Mondays', () => {
    const first = iso(2026, 12, 7);
    const last = iso(2027, 1, 4);
    expect(d.weeksBetween(first, last)).toEqual([first, first + 7, first + 14, first + 21, last]);
    expect(d.weeksBetween(first, first)).toEqual([first]);
    expect(d.weeksBetween(last, first)).toEqual([]);
  });
});
