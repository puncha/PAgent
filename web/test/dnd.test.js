import { describe, expect, it } from 'vitest';
import {
  applyDropToList,
  columnKeyOf,
  getDropNeighbor,
  planOptimisticMove,
  sameIdOrder,
} from '../src/dnd.js';

describe('getDropNeighbor', () => {
  const ids = ['a', 'b', 'c', 'd'];

  it('returns the two neighbours around a drop before a card', () => {
    expect(getDropNeighbor(ids, 'a', 'c', 'before')).toEqual({ before_id: 'c', after_id: 'b' });
    expect(getDropNeighbor(ids, 'd', 'c', 'before')).toEqual({ before_id: 'c', after_id: 'b' });
  });

  it('returns the two neighbours around a drop after a card', () => {
    expect(getDropNeighbor(ids, 'a', 'c', 'after')).toEqual({ before_id: 'd', after_id: 'c' });
    expect(getDropNeighbor(ids, 'a', 'd', 'after')).toEqual({ before_id: null, after_id: 'd' });
  });

  it('uses nulls at the edges of the column', () => {
    expect(getDropNeighbor(ids, 'd', 'a', 'before')).toEqual({ before_id: 'a', after_id: null });
    expect(getDropNeighbor(ids, 'c', null, 'end')).toEqual({ before_id: null, after_id: 'd' });
  });

  it('never includes the dragged card as its own neighbour', () => {
    // Moving b before a: the card before a is nobody, not b itself.
    expect(getDropNeighbor(ids, 'b', 'a', 'before')).toEqual({ before_id: 'a', after_id: null });
    // Moving a after b when it is already there: neighbours ignore a.
    expect(getDropNeighbor(ids, 'a', 'b', 'after')).toEqual({ before_id: 'c', after_id: 'b' });
    expect(getDropNeighbor(ids, 'b', 'c', 'after')).toEqual({ before_id: 'd', after_id: 'c' });
  });

  it('supports dropping into an empty column', () => {
    expect(getDropNeighbor([], 'a', null, 'end')).toEqual({ before_id: null, after_id: null });
    expect(getDropNeighbor(['a'], 'a', null, 'end')).toEqual({ before_id: null, after_id: null });
  });

  it('rejects dropping onto itself or an unknown target', () => {
    expect(getDropNeighbor(ids, 'b', 'b', 'before')).toBeNull();
    expect(getDropNeighbor(ids, 'b', 'b', 'after')).toBeNull();
    expect(getDropNeighbor(ids, 'b', 'zzz', 'before')).toBeNull();
    expect(getDropNeighbor([], 'a', 'b', 'before')).toBeNull();
  });
});

describe('applyDropToList', () => {
  const ids = ['a', 'b', 'c', 'd'];

  it('moves a card before or after a target', () => {
    expect(applyDropToList(ids, 'a', 'c', 'before')).toEqual(['b', 'a', 'c', 'd']);
    expect(applyDropToList(ids, 'a', 'c', 'after')).toEqual(['b', 'c', 'a', 'd']);
    expect(applyDropToList(ids, 'd', 'a', 'before')).toEqual(['d', 'a', 'b', 'c']);
    expect(applyDropToList(ids, 'b', 'd', 'after')).toEqual(['a', 'c', 'd', 'b']);
  });

  it('appends when targetId is null', () => {
    expect(applyDropToList(ids, 'a', null, 'end')).toEqual(['b', 'c', 'd', 'a']);
    expect(applyDropToList(ids, 'd', null, 'end')).toEqual(['a', 'b', 'c', 'd']);
  });

  it('accepts a card coming from another column', () => {
    expect(applyDropToList(['b', 'd'], 'x', 'd', 'before')).toEqual(['b', 'x', 'd']);
    expect(applyDropToList(['b', 'd'], 'x', null, 'end')).toEqual(['b', 'd', 'x']);
    expect(applyDropToList([], 'x', null, 'end')).toEqual(['x']);
  });

  it('does not mutate the input list', () => {
    const original = [...ids];
    applyDropToList(ids, 'a', 'd', 'after');
    expect(ids).toEqual(original);
  });

  it('returns null for invalid drops', () => {
    expect(applyDropToList(ids, 'b', 'b', 'before')).toBeNull();
    expect(applyDropToList(ids, 'b', 'zzz', 'before')).toBeNull();
    expect(applyDropToList([], 'x', 'y', 'before')).toBeNull();
  });
});

describe('sameIdOrder', () => {
  it('compares order element by element', () => {
    expect(sameIdOrder(['a', 'b'], ['a', 'b'])).toBe(true);
    expect(sameIdOrder(['a', 'b'], ['b', 'a'])).toBe(false);
    expect(sameIdOrder(['a'], ['a', 'b'])).toBe(false);
    expect(sameIdOrder([], [])).toBe(true);
    expect(sameIdOrder(null, null)).toBe(true);
    expect(sameIdOrder(['a'], null)).toBe(false);
  });
});

describe('columnKeyOf', () => {
  it('maps dated tasks to their date and undated tasks to inbox', () => {
    expect(columnKeyOf({ date: '2026-12-21' })).toBe('2026-12-21');
    expect(columnKeyOf({ date: null })).toBe('inbox');
    expect(columnKeyOf({})).toBe('inbox');
    expect(columnKeyOf(null)).toBe('inbox');
  });
});

describe('planOptimisticMove', () => {
  const D1 = '2026-12-21';
  const D2 = '2026-12-22';
  const D3 = '2026-12-23';

  function makeView() {
    const tasks = new Map([
      ['a', { id: 'a', title: 'A', date: D1 }],
      ['b', { id: 'b', title: 'B', date: D1 }],
      ['c', { id: 'c', title: 'C', date: D2 }],
      ['d', { id: 'd', title: 'D', date: null }],
    ]);
    const columns = new Map([
      ['inbox', ['d']],
      [D1, ['a', 'b']],
      [D2, ['c']],
      [D3, []],
    ]);
    return { tasks, columns };
  }

  it('moves a task to another date column before a target card', () => {
    const view = makeView();
    const plan = planOptimisticMove(view, { taskId: 'a', toKey: D2, targetId: 'c', place: 'before' });
    expect(plan).not.toBeNull();
    expect(plan.neighbor).toEqual({ before_id: 'c', after_id: null });
    expect(plan.request).toEqual({ date: D2, before_id: 'c' });
    expect(plan.view.columns.get(D1)).toEqual(['b']);
    expect(plan.view.columns.get(D2)).toEqual(['a', 'c']);
    expect(plan.view.tasks.get('a').date).toBe(D2);
    // Inputs are never mutated.
    expect(view.columns.get(D1)).toEqual(['a', 'b']);
    expect(view.columns.get(D2)).toEqual(['c']);
    expect(view.tasks.get('a').date).toBe(D1);
    expect(plan.view.columns).not.toBe(view.columns);
    expect(plan.view.tasks).not.toBe(view.tasks);
  });

  it('appends when dropping into an empty date column', () => {
    const view = makeView();
    const plan = planOptimisticMove(view, { taskId: 'a', toKey: D3, targetId: null, place: 'end' });
    expect(plan.request).toEqual({ date: D3 });
    expect(plan.neighbor).toEqual({ before_id: null, after_id: null });
    expect(plan.view.columns.get(D3)).toEqual(['a']);
    expect(plan.view.columns.get(D1)).toEqual(['b']);
  });

  it('appends after the last card when dropped below the cards', () => {
    const view = makeView();
    const plan = planOptimisticMove(view, { taskId: 'b', toKey: D2, targetId: null, place: 'end' });
    expect(plan.request).toEqual({ date: D2, after_id: 'c' });
    expect(plan.view.columns.get(D1)).toEqual(['a']);
    expect(plan.view.columns.get(D2)).toEqual(['c', 'b']);
  });

  it('moves tasks to the Inbox by clearing the date', () => {
    const view = makeView();
    const plan = planOptimisticMove(view, { taskId: 'c', toKey: 'inbox', targetId: 'd', place: 'before' });
    expect(plan.request).toEqual({ date: null, before_id: 'd' });
    expect(plan.view.tasks.get('c').date).toBeNull();
    expect(plan.view.columns.get('inbox')).toEqual(['c', 'd']);
    expect(plan.view.columns.get(D2)).toEqual([]);
  });

  it('moves Inbox tasks onto a date, inserting before an existing card', () => {
    const view = makeView();
    const plan = planOptimisticMove(view, { taskId: 'd', toKey: D1, targetId: 'b', place: 'before' });
    expect(plan.request).toEqual({ date: D1, before_id: 'b', after_id: 'a' });
    expect(plan.view.columns.get('inbox')).toEqual([]);
    expect(plan.view.columns.get(D1)).toEqual(['a', 'd', 'b']);
    expect(plan.view.tasks.get('d').date).toBe(D1);
  });

  it('places an Inbox task at the top of a dated column', () => {
    const view = makeView();
    const plan = planOptimisticMove(view, { taskId: 'd', toKey: D1, targetId: 'a', place: 'before' });
    expect(plan.request).toEqual({ date: D1, before_id: 'a' });
    expect(plan.view.columns.get(D1)).toEqual(['d', 'a', 'b']);
  });

  it('reorders within the same column and keeps adjacency anchors', () => {
    const view = makeView();
    // Move c to the top of its own column.
    const toTop = planOptimisticMove(view, { taskId: 'c', toKey: D2, targetId: null, place: 'end' });
    expect(toTop).toBeNull(); // already the only card there
  });

  it('reorders within a multi-card column', () => {
    const view = makeView();
    const plan = planOptimisticMove(view, { taskId: 'b', toKey: D1, targetId: 'a', place: 'before' });
    expect(plan).not.toBeNull();
    expect(plan.neighbor).toEqual({ before_id: 'a', after_id: null });
    expect(plan.request).toEqual({ date: D1, before_id: 'a' });
    expect(plan.view.columns.get(D1)).toEqual(['b', 'a']);
    expect(plan.view.columns.get(D2)).toEqual(['c']);

    const toEnd = planOptimisticMove(view, { taskId: 'a', toKey: D1, targetId: 'b', place: 'after' });
    expect(toEnd.neighbor).toEqual({ before_id: null, after_id: 'b' });
    expect(toEnd.request).toEqual({ date: D1, after_id: 'b' });
    expect(toEnd.view.columns.get(D1)).toEqual(['b', 'a']);
  });

  it('returns null for no-op drops and invalid targets', () => {
    const view = makeView();
    // Onto itself.
    expect(planOptimisticMove(view, { taskId: 'a', toKey: D1, targetId: 'a', place: 'before' })).toBeNull();
    // Same place in the same column leaves the order untouched.
    expect(planOptimisticMove(view, { taskId: 'a', toKey: D1, targetId: 'b', place: 'before' })).toBeNull();
    expect(planOptimisticMove(view, { taskId: 'b', toKey: D1, targetId: 'a', place: 'after' })).toBeNull();
    expect(planOptimisticMove(view, { taskId: 'b', toKey: D1, targetId: null, place: 'end' })).toBeNull();
    // Target does not live in the destination column.
    expect(planOptimisticMove(view, { taskId: 'a', toKey: D3, targetId: 'c', place: 'before' })).toBeNull();
    expect(planOptimisticMove(view, { taskId: 'a', toKey: 'inbox', targetId: null, place: 'end' })).not.toBeNull();
    expect(planOptimisticMove(view, { taskId: 'a', toKey: D3, targetId: 'd', place: 'before' })).toBeNull();
    // Unknown task or column.
    expect(planOptimisticMove(view, { taskId: 'zzz', toKey: D1, targetId: null, place: 'end' })).toBeNull();
    expect(planOptimisticMove(view, { taskId: 'a', toKey: '2099-01-01', targetId: null, place: 'end' })).not.toBeNull();
  });

  it('creates a column that did not exist yet when dropping onto it', () => {
    const view = makeView();
    view.columns.delete(D3);
    const plan = planOptimisticMove(view, { taskId: 'd', toKey: D3, targetId: null, place: 'end' });
    expect(plan.request).toEqual({ date: D3 });
    expect(plan.view.columns.get(D3)).toEqual(['d']);
    expect(plan.view.columns.get('inbox')).toEqual([]);
  });
});
