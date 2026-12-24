import { describe, expect, it } from 'vitest';
import { DEFAULT_PREFS, parsePrefs, serializePrefs } from '../src/prefs.js';

describe('parsePrefs', () => {
  it('returns defaults when there are no stored prefs', () => {
    expect(parsePrefs(null)).toEqual(DEFAULT_PREFS);
    expect(parsePrefs('')).toEqual(DEFAULT_PREFS);
  });

  it('reads valid density, weekends and inboxCollapsed values', () => {
    expect(parsePrefs(JSON.stringify({ density: 'compact', weekends: false, inboxCollapsed: true }))).toEqual({
      density: 'compact',
      weekends: false,
      inboxCollapsed: true,
    });
  });

  it('ignores unknown or invalid fields and corrupt JSON', () => {
    expect(parsePrefs(JSON.stringify({ density: 'huge', weekends: 'yes', inboxCollapsed: 1, extra: true }))).toEqual(
      DEFAULT_PREFS,
    );
    expect(parsePrefs('{not json')).toEqual(DEFAULT_PREFS);
    expect(parsePrefs('null')).toEqual(DEFAULT_PREFS);
  });
});

describe('serializePrefs', () => {
  it('round-trips the inboxCollapsed preference alongside density and weekends', () => {
    const raw = serializePrefs({ density: 'compact', weekends: false, inboxCollapsed: true, today: 123 });
    expect(JSON.parse(raw)).toEqual({ density: 'compact', weekends: false, inboxCollapsed: true });
    expect(parsePrefs(raw)).toEqual({ density: 'compact', weekends: false, inboxCollapsed: true });
  });

  it('coerces inboxCollapsed to a boolean', () => {
    expect(JSON.parse(serializePrefs({ density: 'comfort', weekends: true, inboxCollapsed: undefined }))).toEqual({
      density: 'comfort',
      weekends: true,
      inboxCollapsed: false,
    });
  });
});
