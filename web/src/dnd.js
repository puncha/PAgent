// Pure drag-and-drop planning helpers. They know nothing about the DOM: the
// board passes column id lists and receives ordering payloads for the server
// plus an optimistic view for immediate rendering.

/**
 * Compute the neighbor ids needed to drop `draggedId` relative to `targetId`.
 *
 * @param {string[]} ids        ids in the target column, in display order
 *                              (including the dragged card when it is already
 *                              in that column)
 * @param {string} draggedId    the card being dragged
 * @param {string|null} targetId the card under the pointer, or null to append
 *                              at the end of the column
 * @param {'before'|'after'|'end'} place where to put the dragged card relative
 *                              to `targetId`
 * @returns {{before_id: string|null, after_id: string|null}|null} null when the
 *          drop is invalid (onto itself, or target not in the column)
 */
export function getDropNeighbor(ids, draggedId, targetId, place = 'before') {
  if (targetId === draggedId) return null;
  const rest = ids.filter((id) => id !== draggedId);
  if (targetId == null) {
    return { before_id: null, after_id: rest.length ? rest[rest.length - 1] : null };
  }
  const index = rest.indexOf(targetId);
  if (index < 0) return null;
  if (place === 'after') {
    return {
      before_id: index + 1 < rest.length ? rest[index + 1] : null,
      after_id: rest[index],
    };
  }
  return {
    before_id: rest[index],
    after_id: index > 0 ? rest[index - 1] : null,
  };
}

/**
 * Return a new id list with `draggedId` moved relative to `targetId`.
 * Returns null when `targetId` is not part of the list.
 */
export function applyDropToList(ids, draggedId, targetId, place = 'before') {
  if (targetId === draggedId) return null;
  const rest = ids.filter((id) => id !== draggedId);
  if (targetId == null) return [...rest, draggedId];
  const index = rest.indexOf(targetId);
  if (index < 0) return null;
  const insertAt = place === 'after' ? index + 1 : index;
  return [...rest.slice(0, insertAt), draggedId, ...rest.slice(insertAt)];
}

export function sameIdOrder(a, b) {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

/** Column key for a task: its ISO date, or `inbox` when it has none. */
export function columnKeyOf(task) {
  return task && task.date ? task.date : 'inbox';
}

/**
 * Plan an optimistic move.
 *
 * @param {{tasks: Map<string, object>, columns: Map<string, string[]>}} view
 * @param {object} move
 * @param {string} move.taskId
 * @param {string} move.toKey     target column key (`inbox` or `YYYY-MM-DD`)
 * @param {string|null} [move.targetId]
 * @param {'before'|'after'|'end'} [move.place]
 * @returns {{request: object, neighbor: object, view: object}|null}
 *          null for a no-op (dropped onto itself, same position) or invalid target.
 */
export function planOptimisticMove(view, { taskId, toKey, targetId = null, place = 'before' }) {
  const task = view.tasks.get(taskId);
  if (!task) return null;
  const fromKey = columnKeyOf(task);
  if (targetId === taskId) return null;

  const sourceIds = view.columns.get(fromKey) || [];
  const targetIds = toKey === fromKey ? sourceIds : view.columns.get(toKey) || [];
  if (targetId != null && !targetIds.includes(targetId)) return null;

  const neighbor = getDropNeighbor(targetIds, taskId, targetId, place);
  if (!neighbor) return null;

  const newTargetIds = applyDropToList(targetIds, taskId, targetId, place);
  if (!newTargetIds) return null;

  const unchanged = fromKey === toKey && sameIdOrder(newTargetIds, sourceIds);
  if (unchanged) return null;

  const request = { date: toKey === 'inbox' ? null : toKey };
  if (neighbor.before_id) request.before_id = neighbor.before_id;
  if (neighbor.after_id) request.after_id = neighbor.after_id;

  const columns = new Map(view.columns);
  if (fromKey !== toKey) {
    columns.set(fromKey, sourceIds.filter((id) => id !== taskId));
  }
  columns.set(toKey, newTargetIds);

  const tasks = new Map(view.tasks);
  tasks.set(taskId, { ...task, date: request.date });

  return { request, neighbor, view: { tasks, columns } };
}
