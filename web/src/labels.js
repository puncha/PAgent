// Shared label rules and pure, DOM-free state transformations used by the
// board, label dialog, and task dialog.

/** Neutral swatch used for optimistic placeholders until the server responds. */
export const NEUTRAL_LABEL_COLOR = '#b9a78c';

/** Pick a readable ink (dark or light) for a label swatch colour. */
export function contrastInk(hex) {
  const match = /^#([0-9a-f]{6})$/i.exec(hex || '');
  if (!match) return '#1d1712';
  const value = parseInt(match[1], 16);
  const r = (value >> 16) & 255;
  const g = (value >> 8) & 255;
  const b = value & 255;
  const luminance = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
  return luminance > 0.58 ? '#1d1712' : '#fffaf2';
}

/** Client-side mirror of the core label rules; the server remains authoritative. */
export function normalizeLabelToken(raw) {
  const name = String(raw ?? '').trim().replace(/^#+/, '');
  if (!name) return { error: '标签名不能为空' };
  if (/\s/u.test(name)) return { error: `标签名不能包含空白：${name}` };
  if (name.includes('#')) return { error: `标签名不能包含 #：${name}` };
  if (name.includes(',')) return { error: `标签名不能包含逗号：${name}` };
  if (/^[0-9]+$/.test(name)) return { error: `标签名不能全部是数字：${name}` };
  if (/\p{Cc}/u.test(name)) return { error: '标签名包含非法控制字符' };
  return { name };
}

/** Code-point ordering that matches SQLite's BINARY `ORDER BY name ASC`. */
export function compareLabelNames(a, b) {
  if (a < b) return -1;
  if (a > b) return 1;
  return 0;
}

/** Return a sorted shallow copy of a label info list. */
export function sortLabelInfos(labels) {
  return [...(labels || [])].sort((a, b) => compareLabelNames(String(a.name), String(b.name)));
}

/** Remove a label by name from a list, returning a new array. */
export function removeLabelFromList(labels, name) {
  return (labels || []).filter((label) => label.name !== name);
}

/** Insert or replace one label info entry and keep the list sorted. */
export function replaceLabelInfo(labels, info) {
  const name = String(info.name);
  const count = Number(info.task_count);
  const next = removeLabelFromList(labels, name);
  next.push({
    name,
    color: String(info.color),
    task_count: Number.isFinite(count) && count > 0 ? count : 0,
  });
  return sortLabelInfos(next);
}

/** Optimistically rename one label (merging into an existing target keeps its color). */
export function renameLabelInfoList(labels, oldName, newName) {
  const list = labels || [];
  if (oldName === newName) return sortLabelInfos(list.map((label) => ({ ...label })));
  const old = list.find((label) => label.name === oldName);
  if (!old) return sortLabelInfos(list.map((label) => ({ ...label })));
  const target = list.find((label) => label.name === newName);
  const next = [];
  for (const label of list) {
    if (label.name === oldName) continue;
    if (label.name === newName) {
      next.push({
        ...label,
        task_count: (Number(label.task_count) || 0) + (Number(old.task_count) || 0),
      });
    } else {
      next.push({ ...label });
    }
  }
  if (!target) next.push({ ...old, name: newName });
  return sortLabelInfos(next);
}

/** Optimistically recolor one label, returning a new sorted list. */
export function recolorLabelInfo(labels, name, color) {
  return sortLabelInfos(
    (labels || []).map((label) => (label.name === name ? { ...label, color } : { ...label })),
  );
}

/** Map oldName -> newName in a task's label list, deduping while keeping order. */
export function remapTaskLabels(labels, oldName, newName) {
  const out = [];
  for (const name of labels || []) {
    const mapped = name === oldName ? newName : name;
    if (!out.includes(mapped)) out.push(mapped);
  }
  return out;
}

/** Return a new task Map with `oldName` renamed on every task carrying it. */
export function renameLabelOnTasks(tasks, oldName, newName) {
  const next = new Map();
  for (const [id, task] of tasks || []) {
    const labels = Array.isArray(task.labels) ? task.labels : [];
    if (labels.includes(oldName)) {
      next.set(id, { ...task, labels: remapTaskLabels(labels, oldName, newName) });
    } else {
      next.set(id, task);
    }
  }
  return next;
}

/** Return a new task Map with `name` removed from every task carrying it. */
export function removeLabelFromTasks(tasks, name) {
  const next = new Map();
  for (const [id, task] of tasks || []) {
    const labels = Array.isArray(task.labels) ? task.labels : [];
    if (labels.includes(name)) {
      next.set(id, { ...task, labels: labels.filter((label) => label !== name) });
    } else {
      next.set(id, task);
    }
  }
  return next;
}

/** Replace a filtered label name when renaming, returning a new Set. */
export function renameLabelInFilter(filterLabels, oldName, newName) {
  const next = new Set();
  for (const name of filterLabels || []) next.add(name === oldName ? newName : name);
  return next;
}
