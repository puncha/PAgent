// Pure calendar helpers operating on "day numbers": integer days since
// 1970-01-01. Arithmetic is done in UTC so DST and local timezone offsets can
// never shift a date; local-time conversion happens only in todayDay().

const MS_PER_DAY = 86400000;
export const WEEKDAY_LABELS = ['一', '二', '三', '四', '五', '六', '日'];

/** Day number for a calendar date (month is 1-12). */
export function dayFromParts(year, month, day) {
  return Math.floor(Date.UTC(year, month - 1, day) / MS_PER_DAY);
}

/** Calendar parts for a day number. */
export function partsFromDay(n) {
  const d = new Date(n * MS_PER_DAY);
  return { year: d.getUTCFullYear(), month: d.getUTCMonth() + 1, day: d.getUTCDate() };
}

/** Today's local calendar date as a day number. */
export function todayDay(now = new Date()) {
  return dayFromParts(now.getFullYear(), now.getMonth() + 1, now.getDate());
}

/** Parse strict `YYYY-MM-DD`; returns null when invalid. */
export function parseISODate(value) {
  if (typeof value !== 'string') return null;
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value.trim());
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (month < 1 || month > 12 || day < 1 || day > 31) return null;
  const n = dayFromParts(year, month, day);
  const parts = partsFromDay(n);
  if (parts.year !== year || parts.month !== month || parts.day !== day) return null;
  return n;
}

/** Format a day number as `YYYY-MM-DD`. */
export function toISODate(n) {
  const { year, month, day } = partsFromDay(n);
  return `${String(year).padStart(4, '0')}-${String(month).padStart(2, '0')}-${String(day).padStart(2, '0')}`;
}

export function addDays(n, delta) {
  return n + delta;
}

/** 0 = Monday … 6 = Sunday. 1970-01-01 was a Thursday. */
export function weekdayIndex(n) {
  return (((n + 3) % 7) + 7) % 7;
}

export function weekdayLabel(n) {
  return WEEKDAY_LABELS[weekdayIndex(n)];
}

/** Monday of the ISO week containing `n`. */
export function weekStart(n) {
  return n - weekdayIndex(n);
}

/** Dates shown in the week starting at `start` (Monday). */
export function weekDays(start, { weekends = true } = {}) {
  const base = weekStart(start);
  const count = weekends ? 7 : 5;
  return Array.from({ length: count }, (_, i) => base + i);
}

/**
 * ISO-8601 week number and week-year. The week-year is the calendar year of
 * the week's Thursday, which also determines which year owns week 1.
 */
export function isoWeek(n) {
  const thursday = weekStart(n) + 3;
  const year = partsFromDay(thursday).year;
  const jan1 = dayFromParts(year, 1, 1);
  const week = Math.floor((thursday - jan1) / 7) + 1;
  return { week, year };
}

export function isoWeekNumber(n) {
  return isoWeek(n).week;
}

export function yearOf(n) {
  return partsFromDay(n).year;
}

export function monthOf(n) {
  return partsFromDay(n).month;
}

/** Return the same calendar day number in a month offset from n (clamped to month end). */
export function addMonths(n, offset) {
  const p = partsFromDay(n);
  const absolute = p.year * 12 + (p.month - 1) + offset;
  const year = Math.floor(absolute / 12);
  const month = (absolute % 12 + 12) % 12 + 1;
  const lastDay = partsFromDay(dayFromParts(year, month + 1, 0)).day;
  return dayFromParts(year, month, Math.min(p.day, lastDay));
}

export function isSameMonth(a, b) {
  const pa = partsFromDay(a);
  const pb = partsFromDay(b);
  return pa.year === pb.year && pa.month === pb.month;
}

export function formatMonthTitle(year, month) {
  return `${year}年${month}月`;
}

export function formatMonthKey(year, month) {
  return `${year}-${month}`;
}

export function dayNumberText(n) {
  return String(partsFromDay(n).day);
}

/** Small month tag shown on the first day of a month (e.g. `1月`). */
export function monthTag(n) {
  const p = partsFromDay(n);
  return p.day === 1 ? `${p.month}月` : '';
}

export function formatMonthDay(n) {
  const p = partsFromDay(n);
  return `${p.month}月${p.day}日`;
}

export function formatFullDate(n) {
  const p = partsFromDay(n);
  return `${p.year}年${p.month}月${p.day}日 周${weekdayLabel(n)}`;
}

export function formatWeekRange(start) {
  const a = partsFromDay(weekStart(start));
  const b = partsFromDay(weekStart(start) + 6);
  if (a.year !== b.year) {
    return `${a.year}年${a.month}月${a.day}日 – ${b.year}年${b.month}月${b.day}日`;
  }
  if (a.month !== b.month) {
    return `${a.month}月${a.day}日 – ${b.month}月${b.day}日`;
  }
  return `${a.month}月${a.day}日 – ${b.day}日`;
}

/** All week starts (Mondays) in the inclusive range [firstWeekStart, lastWeekStart]. */
export function weeksBetween(firstWeekStart, lastWeekStart) {
  const out = [];
  for (let w = firstWeekStart; w <= lastWeekStart; w += 7) out.push(w);
  return out;
}
