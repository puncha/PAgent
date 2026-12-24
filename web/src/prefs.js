// User interface preferences persisted in localStorage.
export const PREFS_KEY = 'pagent.prefs.v1';

export const DEFAULT_PREFS = Object.freeze({
  density: 'comfort',
  weekends: true,
  inboxCollapsed: false,
});

export function parsePrefs(raw) {
  const prefs = { ...DEFAULT_PREFS };
  if (!raw) return prefs;
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return prefs;
    if (parsed.density === 'compact' || parsed.density === 'comfort') prefs.density = parsed.density;
    if (typeof parsed.weekends === 'boolean') prefs.weekends = parsed.weekends;
    if (typeof parsed.inboxCollapsed === 'boolean') prefs.inboxCollapsed = parsed.inboxCollapsed;
  } catch {
    /* corrupt or unavailable prefs fall back to defaults */
  }
  return prefs;
}

export function serializePrefs({ density, weekends, inboxCollapsed }) {
  return JSON.stringify({ density, weekends, inboxCollapsed: Boolean(inboxCollapsed) });
}
