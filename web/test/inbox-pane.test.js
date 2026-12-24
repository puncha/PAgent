import { describe, expect, it } from 'vitest';
import { applyInboxCollapsed } from '../src/inbox-pane.js';

function makeElements() {
  const pane = document.createElement('aside');
  const toggle = document.createElement('button');
  return { pane, toggle };
}

describe('applyInboxCollapsed', () => {
  it('collapses the pane and updates the accessible labels', () => {
    const { pane, toggle } = makeElements();
    applyInboxCollapsed(pane, toggle, true);
    expect(pane.classList.contains('is-collapsed')).toBe(true);
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(toggle.getAttribute('aria-label')).toBe('展开 Inbox');
    expect(toggle.title).toBe('展开 Inbox');
  });

  it('expands the pane and restores the labels', () => {
    const { pane, toggle } = makeElements();
    applyInboxCollapsed(pane, toggle, true);
    applyInboxCollapsed(pane, toggle, false);
    expect(pane.classList.contains('is-collapsed')).toBe(false);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    expect(toggle.getAttribute('aria-label')).toBe('折叠 Inbox');
    expect(toggle.title).toBe('折叠 Inbox');
  });

  it('is a no-op when elements are missing', () => {
    expect(() => applyInboxCollapsed(null, null, true)).not.toThrow();
  });
});
