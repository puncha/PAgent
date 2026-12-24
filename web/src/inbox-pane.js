// Inbox pane collapse state: applies the class and accessible labels. The
// actual side/bottom layout is handled in CSS so both orientations work.

export function applyInboxCollapsed(pane, toggle, collapsed) {
  if (!pane || !toggle) return;
  const isCollapsed = Boolean(collapsed);
  pane.classList.toggle('is-collapsed', isCollapsed);
  toggle.setAttribute('aria-expanded', String(!isCollapsed));
  const label = isCollapsed ? '展开 Inbox' : '折叠 Inbox';
  toggle.setAttribute('aria-label', label);
  toggle.title = label;
}
