import { afterEach, describe, expect, it } from 'vitest';
import { contrastInk } from '../src/labels.js';
import { openTaskDialog } from '../src/task-dialog.js';

afterEach(() => {
  document.querySelectorAll('.modal-overlay').forEach((node) => node.remove());
  document.body.className = '';
});

describe('openTaskDialog label chips', () => {
  it('sets chip ink from the label colour so active chips stay readable in both themes', () => {
    openTaskDialog({
      mode: 'edit',
      task: {
        id: '01J00000000000000000000000',
        title: '写周报',
        date: '2026-12-23',
        time: '09:00',
        priority: 2,
        done: false,
        labels: ['yellow', 'dark'],
        notes: '',
      },
      labels: [
        { name: 'yellow', color: '#f6e08a', task_count: 1 },
        { name: 'dark', color: '#2a2017', task_count: 1 },
      ],
    });

    const chips = [...document.querySelectorAll('.label-chips .chip')];
    const yellow = chips.find((chip) => chip.dataset.label === 'yellow');
    const dark = chips.find((chip) => chip.dataset.label === 'dark');
    expect(yellow.classList.contains('active')).toBe(true);
    expect(yellow.style.getPropertyValue('--chip-color')).toBe('#f6e08a');
    expect(yellow.style.getPropertyValue('--chip-ink')).toBe('#1d1712');
    expect(dark.style.getPropertyValue('--chip-ink')).toBe('#fffaf2');
    expect(contrastInk('#f6e08a')).not.toBe(contrastInk('#2a2017'));
  });
});
