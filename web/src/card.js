// Task card rendering: left double rail (priority + label colours) and metadata.
import { h } from './dom.js';

const PRIORITY_NAMES = ['无', '低', '中', '高'];

export function stripeFor(labels, labelColors) {
  const colors = labels.map((name) => labelColors.get(name)).filter(Boolean);
  if (colors.length === 0) return 'var(--stripe-empty)';
  if (colors.length === 1) return colors[0];
  const unique = colors.slice(0, 4);
  const step = 100 / unique.length;
  const stops = unique.map((color, i) => `${color} ${Math.round(i * step)}% ${Math.round((i + 1) * step)}%`);
  return `linear-gradient(180deg, ${stops.join(', ')})`;
}

export function cardFor(task, labelColors) {
  if (!task) return null;
  const labels = Array.isArray(task.labels) ? task.labels : [];
  const priority = task.priority || 0;
  const priorityName = PRIORITY_NAMES[priority] || '无';
  const classes = ['card', `prio-${priority}`];
  if (task.done) classes.push('done');
  const marks = '!'.repeat(Math.max(0, Math.min(3, priority)));

  const meta = [];
  if (task.time) meta.push(h('span', { class: 'card-time' }, task.time));
  if (marks) {
    meta.push(h('span', { class: 'card-prio', title: `优先级：${priorityName}` }, marks));
  }
  for (const name of labels) {
    const color = labelColors.get(name) || 'var(--stripe-empty)';
    meta.push(
      h(
        'span',
        { class: 'card-label' },
        h('i', { class: 'card-label-dot', style: { background: color }, 'aria-hidden': 'true' }),
        name,
      ),
    );
  }

  return h(
    'article',
    {
      class: classes.join(' '),
      draggable: 'true',
      tabindex: '0',
      role: 'button',
      dataset: { taskId: task.id },
      style: { '--stripe': stripeFor(labels, labelColors) },
      'aria-label': `${task.title}${labels.length ? `，标签：${labels.join('、')}` : ''}${task.done ? '（已完成）' : ''}，优先级：${priorityName}`,
      title: task.notes ? `${task.title}\n\n${task.notes.slice(0, 160)}` : task.title,
    },
    h(
      'span',
      { class: 'card-rails', 'aria-hidden': 'true' },
      h('span', { class: 'card-prio-rail' }),
      h('span', { class: 'card-stripe' }),
    ),
    h('button', {
      type: 'button',
      class: `card-check${task.done ? ' checked' : ''}`,
      draggable: 'false',
      'aria-label': task.done ? `标记“${task.title}”为未完成` : `标记“${task.title}”为已完成`,
      'aria-pressed': String(Boolean(task.done)),
      title: task.done ? '标记为未完成' : '标记为已完成',
    }, h('span', { class: 'check-glyph', 'aria-hidden': 'true' }, '✓')),
    h(
      'div',
      { class: 'card-body' },
      h('div', { class: 'card-title' }, task.title),
      meta.length ? h('div', { class: 'card-meta' }, meta) : null,
    ),
  );
}
