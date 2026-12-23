import { describe, expect, it } from 'vitest';
import { cardFor, stripeFor } from '../src/card.js';

const COLORS = new Map([
  ['work', '#d9482b'],
  ['home', '#3f9fb5'],
  ['study', '#8a9a3b'],
  ['errand', '#a05bc7'],
  ['extra', '#66788a'],
]);

describe('stripeFor', () => {
  it('falls back to the empty stripe when there are no labels', () => {
    expect(stripeFor([], COLORS)).toBe('var(--stripe-empty)');
    expect(stripeFor(['missing'], COLORS)).toBe('var(--stripe-empty)');
  });

  it('uses a solid colour for a single labelled colour', () => {
    expect(stripeFor(['work'], COLORS)).toBe('#d9482b');
    expect(stripeFor(['missing', 'home'], COLORS)).toBe('#3f9fb5');
  });

  it('splits multiple labels into at most four equal vertical segments', () => {
    expect(stripeFor(['work', 'home'], COLORS)).toBe(
      'linear-gradient(180deg, #d9482b 0% 50%, #3f9fb5 50% 100%)',
    );
    const five = stripeFor(['work', 'home', 'study', 'errand', 'extra'], COLORS);
    expect(five).toContain('#d9482b');
    expect(five).toContain('#a05bc7');
    expect(five).not.toContain('#66788a');
  });
});

describe('cardFor', () => {
  const task = {
    id: '01J00000000000000000000000',
    title: '写周报',
    date: '2026-12-23',
    time: '09:00',
    priority: 3,
    done: false,
    labels: ['work', 'home'],
    notes: '本周进展',
  };

  it('renders priority and label rails as separate tracks', () => {
    const card = cardFor(task, COLORS);
    expect(card.classList.contains('card')).toBe(true);
    expect(card.classList.contains('prio-3')).toBe(true);

    const rails = card.querySelector('.card-rails');
    expect(rails).not.toBeNull();
    expect(rails.getAttribute('aria-hidden')).toBe('true');
    expect([...rails.children].map((node) => node.className)).toEqual(['card-prio-rail', 'card-stripe']);
    expect(card.style.getPropertyValue('--stripe')).toBe(stripeFor(task.labels, COLORS));
    expect(card.querySelector('.card-prio').textContent).toBe('!!!');
  });

  it('falls back to neutral priority, empty label stripe and no marks for an unprioritised card', () => {
    const card = cardFor({ ...task, priority: 0, labels: [] }, COLORS);
    expect(card.classList.contains('prio-0')).toBe(true);
    expect(card.style.getPropertyValue('--stripe')).toBe('var(--stripe-empty)');
    expect(card.querySelector('.card-prio')).toBeNull();
    expect(card.querySelectorAll('.card-label')).toHaveLength(0);
  });

  it('includes labels and priority in the accessible name', () => {
    const card = cardFor(task, COLORS);
    expect(card.getAttribute('aria-label')).toContain('写周报');
    expect(card.getAttribute('aria-label')).toContain('标签：work、home');
    expect(card.getAttribute('aria-label')).toContain('优先级：高');
  });
});
