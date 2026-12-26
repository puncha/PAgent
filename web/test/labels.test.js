import { describe, expect, it } from 'vitest';
import {
  contrastInk,
  normalizeLabelToken,
  recolorLabelInfo,
  remapTaskLabels,
  removeLabelFromList,
  removeLabelFromTasks,
  renameLabelInFilter,
  renameLabelInfoList,
  renameLabelOnTasks,
  replaceLabelInfo,
  sortLabelInfos,
} from '../src/labels.js';

describe('normalizeLabelToken (mirrors core normalize_label)', () => {
  it('accepts ordinary and nested labels', () => {
    expect(normalizeLabelToken('  ##work ')).toEqual({ name: 'work' });
    expect(normalizeLabelToken('项目/子项目')).toEqual({ name: '项目/子项目' });
    expect(normalizeLabelToken('0x10')).toEqual({ name: '0x10' });
    expect(normalizeLabelToken('v2')).toEqual({ name: 'v2' });
    // Full-width comma is a separator in the input handler, not forbidden in names.
    expect(normalizeLabelToken('a，b')).toEqual({ name: 'a，b' });
  });

  it('rejects empty, whitespace, #, ASCII comma, Unicode numeric and control chars', () => {
    expect(normalizeLabelToken('###')).toHaveProperty('error');
    expect(normalizeLabelToken('a b')).toHaveProperty('error');
    expect(normalizeLabelToken('a#b')).toHaveProperty('error');
    expect(normalizeLabelToken('a,b')).toHaveProperty('error');
    expect(normalizeLabelToken('123')).toHaveProperty('error');
    // Non-ASCII numeric-looking words are valid labels in both core and web.
    expect(normalizeLabelToken('三')).toEqual({ name: '三' });
    expect(normalizeLabelToken('②')).toEqual({ name: '②' });
    expect(normalizeLabelToken('a\u0001b')).toHaveProperty('error');
    expect(normalizeLabelToken('a\u0085b')).toHaveProperty('error');
  });
});

describe('contrastInk', () => {
  it('picks dark ink for light swatches and light ink for dark swatches', () => {
    expect(contrastInk('#f6e08a')).toBe('#1d1712');
    expect(contrastInk('#fcf7ec')).toBe('#1d1712');
    expect(contrastInk('#b9a78c')).toBe('#1d1712');
    expect(contrastInk('#111111')).toBe('#fffaf2');
    expect(contrastInk('#5c4b3c')).toBe('#fffaf2');
    expect(contrastInk('#d9482b')).toBe('#fffaf2');
  });

  it('falls back to dark ink for missing or non-hex colours', () => {
    expect(contrastInk('')).toBe('#1d1712');
    expect(contrastInk('var(--rule-strong)')).toBe('#1d1712');
    expect(contrastInk(null)).toBe('#1d1712');
  });
});

describe('label state helpers', () => {
  const sample = [
    { name: 'work', color: '#111111', task_count: 2 },
    { name: 'bug', color: '#222222', task_count: 1 },
    { name: 'home', color: '#333333', task_count: 0 },
  ];

  it('sorts labels deterministically without mutating input', () => {
    const sorted = sortLabelInfos(sample);
    expect(sorted.map((label) => label.name)).toEqual(['bug', 'home', 'work']);
    expect(sample.map((label) => label.name)).toEqual(['work', 'bug', 'home']);
  });

  it('replaces or inserts label infos and keeps counts non-negative', () => {
    const updated = replaceLabelInfo(sample, { name: 'work', color: '#abcdef', task_count: 5 });
    expect(updated.find((label) => label.name === 'work')).toEqual({
      name: 'work',
      color: '#abcdef',
      task_count: 5,
    });
    const added = replaceLabelInfo(sample, { name: 'new', color: '#000000', task_count: -1 });
    expect(added.map((label) => label.name)).toEqual(['bug', 'home', 'new', 'work']);
    expect(added.find((label) => label.name === 'new').task_count).toBe(0);
  });

  it('optimistically renames a label or merges counts into an existing target', () => {
    const renamed = renameLabelInfoList(sample, 'work', 'job');
    expect(renamed.find((label) => label.name === 'job')).toEqual({
      name: 'job',
      color: '#111111',
      task_count: 2,
    });
    expect(renamed.some((label) => label.name === 'work')).toBe(false);

    const merged = renameLabelInfoList(sample, 'work', 'bug');
    expect(merged.find((label) => label.name === 'bug')).toEqual({
      name: 'bug',
      color: '#222222',
      task_count: 3,
    });
    expect(merged.some((label) => label.name === 'work')).toBe(false);
  });

  it('recolors, removes labels and rewrites task label lists without mutating originals', () => {
    const recolored = recolorLabelInfo(sample, 'home', '#999999');
    expect(recolored.find((label) => label.name === 'home').color).toBe('#999999');
    expect(sample.find((label) => label.name === 'home').color).toBe('#333333');

    expect(removeLabelFromList(sample, 'bug').map((label) => label.name)).toEqual(['work', 'home']);

    const tasks = new Map([
      ['t1', { id: 't1', labels: ['work', 'bug'] }],
      ['t2', { id: 't2', labels: ['work', 'work', 'home'] }],
      ['t3', { id: 't3', labels: [] }],
    ]);
    expect(remapTaskLabels(['work', 'bug', 'work'], 'work', 'job')).toEqual(['job', 'bug']);
    const renamedTasks = renameLabelOnTasks(tasks, 'work', 'job');
    expect(renamedTasks.get('t1').labels).toEqual(['job', 'bug']);
    expect(renamedTasks.get('t2').labels).toEqual(['job', 'home']);
    expect(renamedTasks.get('t3').labels).toEqual([]);
    expect(tasks.get('t1').labels).toEqual(['work', 'bug']);

    const removedTasks = removeLabelFromTasks(tasks, 'work');
    expect(removedTasks.get('t1').labels).toEqual(['bug']);
    expect(removedTasks.get('t2').labels).toEqual(['home']);
    expect(removedTasks.get('t3').labels).toEqual([]);
    expect(tasks.get('t2').labels).toEqual(['work', 'work', 'home']);

    expect([...renameLabelInFilter(new Set(['work', 'bug']), 'work', 'job')]).toEqual(['job', 'bug']);
  });
});
