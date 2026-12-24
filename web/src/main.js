// PAgent weekly planner front end.
//
// The board renders a fixed Inbox column and an infinitely scrolling stack of
// ISO weeks (Monday–Sunday). The server's SQLite index is only a cache; every
// mutation goes through the HTTP API and the vault files stay authoritative.
import '@fontsource-variable/fraunces/index.css';
import '@fontsource-variable/fraunces/wght-italic.css';
import '@fontsource-variable/hanken-grotesk/index.css';
import './style.css';

import * as dates from './dates.js';
import { columnKeyOf, planOptimisticMove } from './dnd.js';
import { api } from './api.js';
import { cardFor } from './card.js';
import { h } from './dom.js';
import { applyInboxCollapsed } from './inbox-pane.js';
import { PREFS_KEY, parsePrefs, serializePrefs } from './prefs.js';
import { toast } from './toast.js';
import { openTaskDialog } from './task-dialog.js';
import { openArchiveDialog } from './archive-dialog.js';
import { openLabelDialog } from './label-dialog.js';
import {
  NEUTRAL_LABEL_COLOR,
  recolorLabelInfo,
  removeLabelFromList,
  removeLabelFromTasks,
  renameLabelInFilter,
  renameLabelInfoList,
  renameLabelOnTasks,
  replaceLabelInfo,
  sortLabelInfos,
} from './labels.js';

const POLL_MS = 30000;
const INITIAL_WEEKS_BEFORE = 2;
const INITIAL_WEEKS_AFTER = 3;
const LOAD_MORE_WEEKS = 4;
const EDGE_PX = 380;
const GUTTER_W = 60;
const COMPACT_LIMIT = 3;

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

const state = {
  today: dates.todayDay(),
  weeks: [], // week start day numbers (Mondays), ascending
  tasks: new Map(), // id -> task
  columns: new Map(), // column key ('inbox' | 'YYYY-MM-DD') -> task ids (unfiltered)
  labels: [], // [{ name, color }]
  labelColors: new Map(),
  filterLabels: new Set(),
  density: 'comfort', // 'comfort' | 'compact'
  weekends: true,
  inboxCollapsed: false,
  expanded: new Set(), // column keys expanded from "+N" in compact mode
  drag: null, // { taskId, fromKey }
  modalOpen: false,
  pendingOps: 0, // optimistic mutations in flight
  mutationGen: 0, // bumped on local writes / range changes to discard stale fetches
  dragPointerTarget: null, // pointerdown origin, for ignoring drags from buttons
  fetching: false,
  extending: false,
  pendingRefresh: false,
  loadedOnce: false,
  bgFailed: false,
  adding: false,
  suppressClickUntil: 0,
  periodMonth: 0,
  periodNavigationMonth: 0,
};

const els = {};

function pad2(n) {
  return String(n).padStart(2, '0');
}

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

function loadPrefs() {
  try {
    const prefs = parsePrefs(localStorage.getItem(PREFS_KEY));
    state.density = prefs.density;
    state.weekends = prefs.weekends;
    state.inboxCollapsed = prefs.inboxCollapsed;
  } catch {
    /* localStorage may be unavailable; defaults are fine */
  }
}

function savePrefs() {
  try {
    localStorage.setItem(PREFS_KEY, serializePrefs(state));
  } catch {
    /* ignore */
  }
}

function contrastInk(hex) {
  const match = /^#([0-9a-f]{6})$/i.exec(hex || '');
  if (!match) return '#1d1712';
  const value = parseInt(match[1], 16);
  const r = (value >> 16) & 255;
  const g = (value >> 8) & 255;
  const b = value & 255;
  const luminance = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
  return luminance > 0.58 ? '#1d1712' : '#fffaf2';
}

// ---------------------------------------------------------------------------
// Shell
// ---------------------------------------------------------------------------

function buildShell() {
  const app = document.getElementById('app');
  app.innerHTML = `
    <header class="topbar">
      <div class="masthead">
        <div class="brand" aria-label="PAgent 周计划">
          <img class="brand-mark" src="/icons/icon-192.png" alt="" width="34" height="34" aria-hidden="true" draggable="false" />
          <span class="brand-name">PAgent</span>
          <span class="brand-tag">周计划</span>
        </div>
        <button type="button" class="btn btn-today" id="btn-today" title="回到今天（t）">
          <span class="today-dot" aria-hidden="true"></span>今天
        </button>
        <div class="period">
          <button type="button" class="month-nav" id="month-prev" title="上个月" aria-label="查看上个月">‹</button>
          <div class="period-text">
            <h1 class="period-title" id="period-title">周计划</h1>
            <span class="period-sub" id="period-sub"></span>
          </div>
          <button type="button" class="month-nav" id="month-next" title="下个月" aria-label="查看下个月">›</button>
        </div>
      </div>
      <div class="toolbar">
        <div class="label-tools">
          <div class="label-filter" id="label-filter" role="group" aria-label="按标签筛选（多选需同时具备）"></div>
          <button type="button" class="btn btn-label-manage" id="btn-labels" title="管理标签（l）">管理标签</button>
        </div>
        <div class="toolbar-right">
          <div class="segmented" id="density-toggle" role="group" aria-label="卡片密度">
            <button type="button" data-density="comfort" title="舒适：卡片全部展开">舒适</button>
            <button type="button" data-density="compact" title="紧凑：每格最多 3 张，其余显示 +N（d）">紧凑</button>
          </div>
          <button type="button" class="btn btn-toggle" id="btn-weekends" aria-pressed="true" title="显示或隐藏周末">周末</button>
          <button type="button" class="btn" id="btn-archive" title="归档（/）">归档</button>
          <button type="button" class="btn btn-primary" id="btn-new" title="新建任务（n）">＋ 新建</button>
        </div>
      </div>
    </header>
    <main class="layout">
      <aside class="inbox-pane" id="inbox-pane" aria-label="Inbox">
        <div class="inbox-head">
          <h2 class="inbox-title">Inbox</h2>
          <span class="inbox-count" id="inbox-count" aria-label="Inbox 任务数">0</span>
          <button type="button" class="inbox-toggle" id="inbox-toggle" aria-expanded="true" aria-controls="inbox-body" title="折叠 Inbox" aria-label="折叠 Inbox">
            <span class="inbox-toggle-icon" aria-hidden="true"></span>
          </button>
        </div>
        <div class="inbox-body" id="inbox-body">
          <p class="inbox-hint">随手记下，稍后再排进周计划。</p>
          <form class="quick-add" id="quick-add-form" autocomplete="off">
            <input type="text" id="quick-add-input" name="title" placeholder="记一笔，回车收进 Inbox…" maxlength="200" aria-label="快速添加到 Inbox" />
            <button type="submit" class="quick-add-btn" title="添加到 Inbox" aria-label="添加到 Inbox">↵</button>
          </form>
          <div class="inbox-list column" id="inbox-list" data-column="inbox" role="list" aria-label="Inbox 任务"></div>
        </div>
      </aside>
      <section class="board-pane" aria-label="周计划">
        <div class="board-scroll" id="board-scroll">
          <div class="edge-load-sentinel edge-load-top" id="edge-load-top" aria-hidden="true"></div>
          <div class="weekday-head" id="weekday-head"></div>
          <div class="weeks" id="weeks"></div>
          <div class="edge-load-sentinel edge-load-bottom" id="edge-load-bottom" aria-hidden="true"></div>
        </div>
      </section>
    </main>
  `;

  els.topbar = app.querySelector('.topbar');
  els.btnToday = document.getElementById('btn-today');
  els.periodTitle = document.getElementById('period-title');
  els.periodSub = document.getElementById('period-sub');
  els.monthPrev = document.getElementById('month-prev');
  els.monthNext = document.getElementById('month-next');
  els.labelFilter = document.getElementById('label-filter');
  els.btnLabels = document.getElementById('btn-labels');
  els.densityToggle = document.getElementById('density-toggle');
  els.btnWeekends = document.getElementById('btn-weekends');
  els.btnArchive = document.getElementById('btn-archive');
  els.btnNew = document.getElementById('btn-new');
  els.inboxPane = document.getElementById('inbox-pane');
  els.inboxCount = document.getElementById('inbox-count');
  els.inboxToggle = document.getElementById('inbox-toggle');
  els.quickAddForm = document.getElementById('quick-add-form');
  els.quickAddInput = document.getElementById('quick-add-input');
  els.inboxList = document.getElementById('inbox-list');
  els.head = document.getElementById('weekday-head');
  els.weeks = document.getElementById('weeks');
  els.scroll = document.getElementById('board-scroll');
  els.edgeTop = document.getElementById('edge-load-top');
  els.edgeBottom = document.getElementById('board-scroll').querySelector('.edge-load-bottom');
}

// ---------------------------------------------------------------------------
// Data loading
// ---------------------------------------------------------------------------

function rangeOfWeeks() {
  return {
    from: dates.toISODate(state.weeks[0]),
    to: dates.toISODate(state.weeks[state.weeks.length - 1] + 6),
  };
}

async function fetchBoardData() {
  const { from, to } = rangeOfWeeks();
  const [board, labelsResponse] = await Promise.all([api.board(from, to), api.labels()]);
  return { board: board || { tasks: [], inbox: [] }, labels: (labelsResponse && labelsResponse.labels) || [] };
}

function applyData(data) {
  const labels = Array.isArray(data.labels) ? data.labels : [];
  state.labels = labels;
  state.labelColors = new Map(labels.map((l) => [l.name, l.color]));

  const tasks = new Map();
  const columns = new Map();
  columns.set('inbox', []);
  for (const start of state.weeks) {
    for (const day of dates.weekDays(start, { weekends: true })) {
      columns.set(dates.toISODate(day), []);
    }
  }
  const boardTasks = Array.isArray(data.board.tasks) ? data.board.tasks : [];
  const boardInbox = Array.isArray(data.board.inbox) ? data.board.inbox : [];
  for (const task of boardInbox) {
    tasks.set(task.id, task);
    columns.get('inbox').push(task.id);
  }
  for (const task of boardTasks) {
    tasks.set(task.id, task);
    if (!task.date) continue;
    const column = columns.get(task.date);
    if (column) column.push(task.id);
    else columns.set(task.date, [task.id]);
  }
  // Drop label filters for labels that no longer exist.
  const existing = new Set(labels.map((l) => l.name));
  for (const name of [...state.filterLabels]) {
    if (!existing.has(name)) state.filterLabels.delete(name);
  }

  state.tasks = tasks;
  state.columns = columns;
}

// Serialize board fetches and week-range changes so an in-flight request can
// never apply stale data over a completed mutation or a new range.
let boardQueue = Promise.resolve();
function enqueueBoardTask(fn) {
  const next = boardQueue.then(fn, fn);
  boardQueue = next.catch(() => {});
  return next;
}

function refreshAll({ silent = true } = {}) {
  return enqueueBoardTask(() => performRefresh({ silent }));
}

async function performRefresh({ silent }) {
  if (state.pendingOps > 0 || state.drag) {
    state.pendingRefresh = true;
    return;
  }
  const gen = state.mutationGen;
  state.fetching = true;
  try {
    const data = await fetchBoardData();
    if (gen !== state.mutationGen || state.pendingOps > 0 || state.drag) {
      // A local write or range change happened while the request was in flight.
      state.pendingRefresh = true;
      return;
    }
    applyData(data);
    state.loadedOnce = true;
    state.bgFailed = false;
    renderWeekdayHead();
    renderControls();
    renderLabels();
    renderInbox();
    renderWeeks();
    updatePeriodFromScroll();
  } catch (err) {
    const message = err && err.message ? err.message : '未知错误';
    if (!silent) {
      toast(`加载失败：${message}`, 'error');
    } else if (!state.bgFailed) {
      state.bgFailed = true;
      toast(`同步失败：${message}`, 'error');
    }
  } finally {
    state.fetching = false;
    kickRefresh();
    maybeLoadMore();
  }
}

function kickRefresh() {
  if (!state.pendingRefresh) return;
  if (state.fetching || state.extending || state.pendingOps > 0 || state.drag) return;
  state.pendingRefresh = false;
  refreshAll({ silent: true });
}

// ---------------------------------------------------------------------------
// Columns & rendering
// ---------------------------------------------------------------------------

function visibleIds(key) {
  const ids = state.columns.get(key) || [];
  if (state.filterLabels.size === 0) return ids;
  return ids.filter((id) => {
    const task = state.tasks.get(id);
    if (!task) return false;
    for (const label of state.filterLabels) {
      if (!task.labels.includes(label)) return false;
    }
    return true;
  });
}

function columnChildren(key, ids) {
  const compact = state.density === 'compact';
  const expanded = state.expanded.has(key);
  const limit = compact && !expanded ? COMPACT_LIMIT : Infinity;
  const shown = ids.slice(0, limit);
  const nodes = shown.map((id) => cardFor(state.tasks.get(id), state.labelColors)).filter(Boolean);
  const hidden = ids.length - shown.length;
  if (hidden > 0) {
    nodes.push(
      h(
        'button',
        {
          type: 'button',
          class: 'more-btn',
          dataset: { more: key },
          'aria-label': `展开其余 ${hidden} 个任务`,
        },
        `+${hidden} 更多`,
      ),
    );
  } else if (compact && expanded && ids.length > COMPACT_LIMIT) {
    nodes.push(h('button', { type: 'button', class: 'more-btn more-less', dataset: { less: key } }, '收起'));
  }
  return nodes;
}

function renderInbox() {
  const ids = visibleIds('inbox');
  els.inboxCount.textContent = String(ids.length);
  els.inboxCount.classList.toggle('is-empty', ids.length === 0);
  els.inboxCount.setAttribute('aria-label', `Inbox 任务数：${ids.length}`);
  els.inboxList.replaceChildren(...columnChildren('inbox', ids));
}

function renderInboxCollapsed() {
  applyInboxCollapsed(els.inboxPane, els.inboxToggle, state.inboxCollapsed);
}

function setInboxCollapsed(collapsed) {
  const next = Boolean(collapsed);
  if (state.inboxCollapsed === next) return;
  state.inboxCollapsed = next;
  savePrefs();
  renderInboxCollapsed();
  updatePeriodFromScroll();
  maybeLoadMore();
}

function dayCell(day) {
  const iso = dates.toISODate(day);
  const ids = visibleIds(iso);
  const classes = ['day-cell'];
  if (day === state.today) classes.push('today');
  if (!dates.isSameMonth(day, state.today)) classes.push('other-month');
  if (dates.weekdayIndex(day) >= 5) classes.push('weekend');
  if (ids.length === 0) classes.push('is-empty');
  const monthTag = dates.monthTag(day);
  const cards = columnChildren(iso, ids);

  return h(
    'div',
    {
      class: classes.join(' '),
      dataset: { date: iso, column: iso },
      role: 'gridcell',
      'aria-label': `${dates.formatMonthDay(day)} 周${dates.weekdayLabel(day)}${day === state.today ? '（今天）' : ''}，${ids.length} 个任务`,
    },
    h(
      'div',
      { class: 'day-head' },
      h('span', { class: 'day-num' }, dates.dayNumberText(day)),
      monthTag ? h('span', { class: 'day-month-tag' }, monthTag) : null,
      h(
        'button',
        { type: 'button', class: 'day-add', dataset: { add: iso }, title: `在 ${iso} 新建任务（或双击空白处）`, 'aria-label': `在 ${iso} 新建任务` },
        '＋',
      ),
    ),
    h('div', { class: 'cards' }, cards),
  );
}

function renderWeeks() {
  const scrollTop = els.scroll.scrollTop;
  const cols = state.weekends ? 7 : 5;
  els.weeks.style.setProperty('--cols', String(cols));
  els.weeks.style.setProperty('--gutter-w', `${GUTTER_W}px`);
  const currentIsoYear = dates.isoWeek(dates.weekStart(state.today)).year;
  const fragment = document.createDocumentFragment();
  for (const start of state.weeks) {
    const { week: weekNo, year: weekYear } = dates.isoWeek(start);
    const days = dates.weekDays(start, { weekends: state.weekends });
    const row = h(
      'div',
      { class: 'week-row', dataset: { weekStart: dates.toISODate(start) }, role: 'row' },
      h(
        'div',
        { class: 'week-label', title: `${weekYear} 年第 ${weekNo} 周（ISO 周）` },
        weekYear !== currentIsoYear ? h('span', { class: 'week-year' }, String(weekYear)) : null,
        h('span', { class: 'week-no' }, pad2(weekNo)),
        h('span', { class: 'week-cap' }, '周'),
      ),
      ...days.map(dayCell),
    );
    fragment.appendChild(row);
  }
  els.weeks.replaceChildren(fragment);
  els.scroll.scrollTop = scrollTop;
}

function renderWeekdayHead() {
  const cols = state.weekends ? 7 : 5;
  els.head.style.setProperty('--cols', String(cols));
  els.head.style.setProperty('--gutter-w', `${GUTTER_W}px`);
  const todayIdx = dates.weekdayIndex(state.today);
  const nodes = [h('div', { class: 'head-gutter', 'aria-hidden': 'true' }, '周')];
  dates.WEEKDAY_LABELS.slice(0, cols).forEach((label, index) => {
    const classes = ['head-day'];
    if (index >= 5) classes.push('weekend');
    if (index === todayIdx) classes.push('is-today');
    nodes.push(h('div', { class: classes.join(' '), 'aria-label': `星期${label}` }, label));
  });
  els.head.replaceChildren(...nodes);
}

function renderLabels() {
  const box = els.labelFilter;
  box.replaceChildren();
  if (state.labels.length === 0) {
    box.hidden = true;
    return;
  }
  box.hidden = false;
  for (const label of state.labels) {
    const active = state.filterLabels.has(label.name);
    box.appendChild(
      h(
        'button',
        {
          type: 'button',
          class: `label-chip${active ? ' active' : ''}`,
          dataset: { label: label.name },
          'aria-pressed': String(active),
          title: active ? `取消筛选 #${label.name}` : `按 #${label.name} 筛选（多选为同时具备）`,
          style: { '--chip-color': label.color, '--chip-ink': contrastInk(label.color) },
        },
        h('i', { class: 'label-dot', 'aria-hidden': 'true' }),
        h('span', {}, label.name),
      ),
    );
  }
  if (state.filterLabels.size > 0) {
    box.appendChild(
      h('button', { type: 'button', class: 'label-clear', dataset: { labelClear: '1' }, title: '清除全部标签筛选' }, '清除筛选'),
    );
  }
}

function renderControls() {
  for (const button of els.densityToggle.querySelectorAll('[data-density]')) {
    const active = button.dataset.density === state.density;
    button.classList.toggle('active', active);
    button.setAttribute('aria-pressed', String(active));
  }
  els.btnWeekends.classList.toggle('active', state.weekends);
  els.btnWeekends.setAttribute('aria-pressed', String(state.weekends));
  els.btnNew.title = '新建任务（n）';
}

function renderBoardPreservingScroll() {
  const scrollTop = els.scroll.scrollTop;
  renderInbox();
  renderWeeks();
  els.scroll.scrollTop = scrollTop;
}

// ---------------------------------------------------------------------------
// Period title & scrolling
// ---------------------------------------------------------------------------

function updatePeriodFromScroll() {
  const rows = els.weeks.children;
  if (rows.length === 0) return;
  if (lastScrollDir !== 0) state.periodNavigationMonth = 0;
  if (state.periodNavigationMonth) {
    setPeriodForMonth(state.periodNavigationMonth);
    return;
  }
  const headH = els.head.offsetHeight || 0;
  const viewH = Math.max(0, els.scroll.clientHeight - headH);
  const probe = els.scroll.scrollTop + headH + viewH * 0.35;
  let active = rows[rows.length - 1];
  for (const row of rows) {
    if (probe < row.offsetTop + row.offsetHeight) {
      active = row;
      break;
    }
  }
  const start = dates.parseISODate(active.dataset.weekStart);
  if (start == null) return;
  const cols = state.weekends ? 7 : 5;
  const focus = start + (cols === 7 ? 3 : 2);
  const parts = dates.partsFromDay(focus);
  state.periodMonth = dates.dayFromParts(parts.year, parts.month, 1);
  els.periodTitle.textContent = dates.formatMonthTitle(parts.year, parts.month);
  const { week } = dates.isoWeek(start);
  els.periodSub.textContent = `第 ${week} 周 · ${dates.formatWeekRange(start)}`;
}

function scrollToWeek(start) {
  const row = els.weeks.querySelector(`.week-row[data-week-start="${dates.toISODate(start)}"]`);
  if (!row) return;
  const headH = els.head.offsetHeight || 0;
  els.scroll.scrollTop = Math.max(0, row.offsetTop - headH);
  markProgrammaticScroll();
  updatePeriodFromScroll();
}

function scrollToToday() {
  scrollToWeek(dates.weekStart(state.today));
}

function setPeriodForMonth(monthStart) {
  const parts = dates.partsFromDay(monthStart);
  const firstDay = dates.dayFromParts(parts.year, parts.month, 1);
  const start = dates.weekStart(firstDay);
  state.periodMonth = firstDay;
  els.periodTitle.textContent = dates.formatMonthTitle(parts.year, parts.month);
  const { week } = dates.isoWeek(start);
  els.periodSub.textContent = `第 ${week} 周 · ${dates.formatWeekRange(start)}`;
}

async function goMonth(offset) {
  const base = state.periodNavigationMonth || state.periodMonth || dates.dayFromParts(
    dates.partsFromDay(state.today).year,
    dates.partsFromDay(state.today).month,
    1,
  );
  return enqueueBoardTask(async () => {
    const target = dates.addMonths(base, offset);
    const targetParts = dates.partsFromDay(target);
    const monthStart = dates.dayFromParts(targetParts.year, targetParts.month, 1);
    const targetWeek = dates.weekStart(monthStart);
    state.periodNavigationMonth = monthStart;
    state.periodMonth = monthStart;
    setPeriodForMonth(monthStart);

    const first = state.weeks[0];
    const last = state.weeks[state.weeks.length - 1];
    if (targetWeek < first || targetWeek > last) {
      state.weeks = [];
      for (let i = -INITIAL_WEEKS_BEFORE; i <= INITIAL_WEEKS_AFTER; i += 1) {
        state.weeks.push(targetWeek + i * 7);
      }
      state.mutationGen += 1;
      await performRefresh({ silent: true });
    }
    scrollToWeek(targetWeek);
  });
}

function scrollCellIntoView(cell) {
  const scroller = els.scroll;
  const headH = els.head.offsetHeight || 0;
  const cellRect = cell.getBoundingClientRect();
  const scrollRect = scroller.getBoundingClientRect();
  const visibleTop = scrollRect.top + headH;
  const visibleBottom = scrollRect.bottom;
  if (cellRect.top < visibleTop || cellRect.bottom > visibleBottom) {
    const target = scroller.scrollTop + (cellRect.top - scrollRect.top) - headH;
    scroller.scrollTo({ top: Math.max(0, target), behavior: 'smooth' });
  }
}

function ensureTodayInWeeks() {
  const start = dates.weekStart(state.today);
  if (state.weeks.includes(start)) return false;
  state.weeks = [];
  for (let i = -INITIAL_WEEKS_BEFORE; i <= INITIAL_WEEKS_AFTER; i += 1) state.weeks.push(start + i * 7);
  return true;
}

async function goToday() {
  state.today = dates.todayDay();
  return enqueueBoardTask(async () => {
    const rebuilt = ensureTodayInWeeks();
    if (rebuilt) {
      state.mutationGen += 1;
      renderWeekdayHead();
      renderWeeks();
    }
    await performRefresh({ silent: true });
    scrollToToday();
  });
}

async function revealDate(iso) {
  if (!iso) return;
  const day = dates.parseISODate(iso);
  if (day == null) return;
  const start = dates.weekStart(day);
  return enqueueBoardTask(async () => {
    const first = state.weeks[0];
    const last = state.weeks[state.weeks.length - 1];
    if (start < first || start > last) {
      state.weeks = [];
      for (let i = -INITIAL_WEEKS_BEFORE; i <= INITIAL_WEEKS_AFTER; i += 1) state.weeks.push(start + i * 7);
      state.mutationGen += 1;
      await performRefresh({ silent: true });
      scrollToWeek(start);
    } else if (!els.weeks.children.length) {
      await performRefresh({ silent: true });
      scrollToWeek(start);
    }
    else {
      scrollToWeek(start);
    }
    const cell = els.weeks.querySelector(`.day-cell[data-date="${iso}"]`);
    if (cell) scrollCellIntoView(cell);
    else scrollToWeek(start);
  });
}

let scrollRaf = 0;
let lastScrollTop = 0;
let lastScrollDir = 0; // -1 scrolling up, +1 scrolling down, 0 unknown/programmatic
function onBoardScroll() {
  if (scrollRaf) return;
  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0;
    syncScrollDirection();
    updatePeriodFromScroll();
    maybeLoadMore(lastScrollDir);
  });
}

function syncScrollDirection() {
  const top = els.scroll.scrollTop;
  if (top > lastScrollTop + 0.5) lastScrollDir = 1;
  else if (top < lastScrollTop - 0.5) lastScrollDir = -1;
  else lastScrollDir = 0;
  lastScrollTop = top;
}

// Programmatic scroll changes (scrolling to today, preserving position when
// weeks are prepended) must not count as the user heading towards an edge.
function markProgrammaticScroll() {
  lastScrollTop = els.scroll.scrollTop;
  lastScrollDir = 0;
}

// Only extend in the direction the user is actually scrolling. Without this a
// prepended block keeps the viewport the same distance from the top and would
// trigger another load forever.
function maybeLoadMore(direction = 0) {
  if (!state.loadedOnce) return;
  if (state.extending || state.fetching || state.pendingOps > 0 || state.drag || state.modalOpen) return;
  const { scrollTop, clientHeight, scrollHeight } = els.scroll;
  const nearTop = scrollTop < EDGE_PX && (direction <= 0 || direction === -1);
  const nearBottom = scrollHeight - scrollTop - clientHeight < EDGE_PX && (direction >= 0 || direction === 1);
  if (nearTop) {
    extendWeeks('top');
  } else if (nearBottom) {
    extendWeeks('bottom');
  }
}

function extendWeeks(direction) {
  return enqueueBoardTask(() => performExtendWeeks(direction));
}

async function performExtendWeeks(direction) {
  if (state.extending || state.pendingOps > 0 || state.drag) return false;
  const previousWeeks = [...state.weeks];
  state.extending = true;
  try {
    let added;
    if (direction === 'top') {
      const first = state.weeks[0];
      added = [];
      for (let i = LOAD_MORE_WEEKS; i >= 1; i -= 1) added.push(first - i * 7);
      state.weeks = [...added, ...state.weeks];
    } else {
      const last = state.weeks[state.weeks.length - 1];
      added = [];
      for (let i = 1; i <= LOAD_MORE_WEEKS; i += 1) added.push(last + i * 7);
      state.weeks = [...state.weeks, ...added];
    }
    const gen = state.mutationGen;
    const data = await fetchBoardData();
    if (gen !== state.mutationGen || state.drag) {
      state.weeks = previousWeeks;
      state.pendingRefresh = true;
      return false;
    }
    const oldHeight = els.weeks.scrollHeight;
    const oldTop = els.scroll.scrollTop;
    applyData(data);
    renderLabels();
    renderInbox();
    renderWeeks(); // restores oldTop internally
    if (direction === 'top') {
      const delta = Math.max(0, els.weeks.scrollHeight - oldHeight);
      els.scroll.scrollTop = oldTop + delta;
    } else {
      els.scroll.scrollTop = oldTop;
    }
    markProgrammaticScroll();
    updatePeriodFromScroll();
    return true;
  } catch (err) {
    state.weeks = previousWeeks;
    renderDayRangeSafely();
    markProgrammaticScroll();
    toast(`加载更多周失败：${err && err.message ? err.message : '未知错误'}`, 'error');
    return false;
  } finally {
    state.extending = false;
    kickRefresh();
  }
}

function renderDayRangeSafely() {
  // Columns for weeks that failed to load do not exist yet; rendering is still
  // safe (they show as empty cells) and the next refresh fills them in.
  renderWeeks();
}

// ---------------------------------------------------------------------------
// Mutations
// ---------------------------------------------------------------------------

async function quickAdd(event) {
  event.preventDefault();
  if (state.adding) return;
  const input = els.quickAddInput;
  const title = input.value.trim();
  if (!title) {
    input.focus();
    return;
  }
  state.adding = true;
  state.pendingOps += 1;
  state.mutationGen += 1;
  const gen = state.mutationGen;
  try {
    const task = await api.createTask({ title });
    if (gen === state.mutationGen) {
      input.value = '';
      state.tasks = new Map(state.tasks).set(task.id, task);
      const inbox = state.columns.get('inbox') || [];
      if (!inbox.includes(task.id)) {
        state.columns = new Map(state.columns).set('inbox', [...inbox, task.id]);
      }
      renderInbox();
    }
  } catch (err) {
    toast(`添加失败：${err && err.message ? err.message : '未知错误'}`, 'error');
  } finally {
    state.adding = false;
    state.pendingOps -= 1;
    kickRefresh();
    input.focus();
  }
}

async function toggleDone(taskId, done) {
  const previous = state.tasks.get(taskId);
  if (!previous) return;
  state.pendingOps += 1;
  state.mutationGen += 1;
  const optimistic = { ...previous, done, done_at: done ? new Date().toISOString() : null };
  state.tasks = new Map(state.tasks).set(taskId, optimistic);
  renderBoardPreservingScroll();
  try {
    const updated = await api.patchTask(taskId, { done });
    state.tasks = new Map(state.tasks).set(taskId, updated);
  } catch (err) {
    state.tasks = new Map(state.tasks).set(taskId, previous);
    toast(`更新失败：${err && err.message ? err.message : '未知错误'}`, 'error');
    state.pendingRefresh = true;
  } finally {
    state.pendingOps -= 1;
    renderBoardPreservingScroll();
    kickRefresh();
  }
}

function handleModalClosed() {
  state.modalOpen = false;
  kickRefresh();
}

async function afterSave(saved) {
  toast(`已保存：${saved.title}`, 'success');
  await refreshAll({ silent: true });
  if (saved.date) revealDate(saved.date);
}

function openCreate(dateIso) {
  if (state.modalOpen) return;
  state.modalOpen = true;
  const defaultDate = typeof dateIso === 'string' && dateIso ? dateIso : dates.toISODate(state.today);
  openTaskDialog({
    mode: 'create',
    task: null,
    defaultDate,
    labels: state.labels,
    onClose: handleModalClosed,
    onSaved: async (saved) => {
      toast(`已创建：${saved.title}`, 'success');
      await refreshAll({ silent: true });
      if (saved.date) revealDate(saved.date);
    },
  });
}

function openEdit(taskId) {
  if (state.modalOpen) return;
  const task = state.tasks.get(taskId);
  if (!task) {
    toast('这个任务已经不存在了，正在刷新…', 'error');
    refreshAll({ silent: true });
    return;
  }
  state.modalOpen = true;
  openTaskDialog({
    mode: 'edit',
    task,
    labels: state.labels,
    onClose: handleModalClosed,
    onSaved: afterSave,
    onArchived: async (saved) => {
      toast(`已归档：${saved.title}`, 'success');
      await refreshAll({ silent: true });
    },
    onDeleted: async (deleted) => {
      toast(`已删除：${deleted.title}（文件已移入 .pagent/trash/）`, 'success');
      await refreshAll({ silent: true });
    },
  });
}

function openArchive() {
  if (state.modalOpen) return;
  state.modalOpen = true;
  openArchiveDialog({
    colorOf: (name) => state.labelColors.get(name) || 'var(--stripe-empty)',
    onClose: handleModalClosed,
    onRestored: async (task) => {
      toast(`已恢复：${task.title}`, 'success');
      await refreshAll({ silent: true });
      if (task.date) revealDate(task.date);
    },
    onDeleted: async (task) => {
      toast(`已永久删除：${task.title}`, 'success');
      await refreshAll({ silent: true });
    },
    onTrashRestored: async (task) => {
      toast(`已从回收站恢复：${task.title}`, 'success');
      await refreshAll({ silent: true });
      if (task.date && !task.archived) revealDate(task.date);
    },
    onTrashPurged: async (count) => {
      toast(
        count > 0 ? `已清空回收站（${count} 个文件）` : '回收站已经是空的',
        'success',
      );
    },
  });
}

// ---------------------------------------------------------------------------
// Label management actions (called by the label dialog)
// ---------------------------------------------------------------------------

function snapshotLabelState() {
  return {
    labels: state.labels,
    labelColors: state.labelColors,
    filterLabels: new Set(state.filterLabels),
    tasks: state.tasks,
  };
}

function restoreLabelState(snapshot) {
  state.labels = snapshot.labels;
  state.labelColors = snapshot.labelColors;
  state.filterLabels = snapshot.filterLabels;
  state.tasks = snapshot.tasks;
  renderLabels();
  renderBoardPreservingScroll();
}

function labelColorsOf(labels) {
  return new Map((labels || []).map((label) => [label.name, label.color]));
}

async function createLabelAction(name) {
  const snapshot = snapshotLabelState();
  state.pendingOps += 1;
  state.mutationGen += 1;
  const existing = state.labels.some((label) => label.name === name);
  const optimisticLabels = existing
    ? sortLabelInfos(state.labels)
    : sortLabelInfos([...state.labels, { name, color: NEUTRAL_LABEL_COLOR, task_count: 0 }]);
  state.labels = optimisticLabels;
  state.labelColors = labelColorsOf(optimisticLabels);
  renderLabels();
  try {
    const info = await api.createLabel(name);
    const reconciled = replaceLabelInfo(state.labels, info);
    state.labels = reconciled;
    state.labelColors = labelColorsOf(reconciled);
    renderLabels();
    state.pendingRefresh = true;
    return info;
  } catch (err) {
    restoreLabelState(snapshot);
    state.pendingRefresh = true;
    throw err;
  } finally {
    state.pendingOps -= 1;
    kickRefresh();
  }
}

async function renameLabelAction(oldName, newName) {
  const snapshot = snapshotLabelState();
  state.pendingOps += 1;
  state.mutationGen += 1;
  const optimisticLabels = renameLabelInfoList(state.labels, oldName, newName);
  state.labels = optimisticLabels;
  state.labelColors = labelColorsOf(optimisticLabels);
  state.filterLabels = renameLabelInFilter(state.filterLabels, oldName, newName);
  state.tasks = renameLabelOnTasks(state.tasks, oldName, newName);
  renderLabels();
  renderBoardPreservingScroll();
  try {
    const info = await api.patchLabel(oldName, { name: newName });
    let reconciled = removeLabelFromList(state.labels, info.name);
    reconciled = replaceLabelInfo(reconciled, info);
    state.labels = reconciled;
    state.labelColors = labelColorsOf(reconciled);
    if (info.name !== newName) {
      state.filterLabels = renameLabelInFilter(state.filterLabels, newName, info.name);
      state.tasks = renameLabelOnTasks(state.tasks, newName, info.name);
    }
    renderLabels();
    renderBoardPreservingScroll();
    state.pendingRefresh = true;
    return info;
  } catch (err) {
    restoreLabelState(snapshot);
    state.pendingRefresh = true;
    throw err;
  } finally {
    state.pendingOps -= 1;
    kickRefresh();
  }
}

async function recolorLabelAction(name, color) {
  const snapshot = snapshotLabelState();
  state.pendingOps += 1;
  state.mutationGen += 1;
  const optimisticLabels = recolorLabelInfo(state.labels, name, color);
  state.labels = optimisticLabels;
  state.labelColors = labelColorsOf(optimisticLabels);
  renderLabels();
  renderBoardPreservingScroll();
  try {
    const info = await api.patchLabel(name, { color });
    const reconciled = replaceLabelInfo(state.labels, info);
    state.labels = reconciled;
    state.labelColors = labelColorsOf(reconciled);
    renderLabels();
    renderBoardPreservingScroll();
    state.pendingRefresh = true;
    return info;
  } catch (err) {
    restoreLabelState(snapshot);
    state.pendingRefresh = true;
    throw err;
  } finally {
    state.pendingOps -= 1;
    kickRefresh();
  }
}

async function deleteLabelAction(name) {
  const snapshot = snapshotLabelState();
  state.pendingOps += 1;
  state.mutationGen += 1;
  const optimisticLabels = removeLabelFromList(state.labels, name);
  state.labels = optimisticLabels;
  state.labelColors = labelColorsOf(optimisticLabels);
  state.filterLabels = new Set([...state.filterLabels].filter((label) => label !== name));
  state.tasks = removeLabelFromTasks(state.tasks, name);
  renderLabels();
  renderBoardPreservingScroll();
  try {
    await api.deleteLabel(name);
    state.pendingRefresh = true;
    return { deleted: true, name };
  } catch (err) {
    restoreLabelState(snapshot);
    state.pendingRefresh = true;
    throw err;
  } finally {
    state.pendingOps -= 1;
    kickRefresh();
  }
}

async function reloadLabelsAction() {
  const response = await api.labels();
  const labels = sortLabelInfos(
    (Array.isArray(response && response.labels) ? response.labels : []).map((label) => {
      const count = Number(label.task_count);
      return {
        name: String(label.name),
        color: String(label.color),
        task_count: Number.isFinite(count) && count > 0 ? count : 0,
      };
    }),
  );
  state.labels = labels;
  state.labelColors = labelColorsOf(labels);
  const existing = new Set(labels.map((label) => label.name));
  for (const name of [...state.filterLabels]) {
    if (!existing.has(name)) state.filterLabels.delete(name);
  }
  renderLabels();
  state.pendingRefresh = true;
  kickRefresh();
  return labels.map((label) => ({ ...label }));
}

function openLabels() {
  if (state.modalOpen) return;
  state.modalOpen = true;
  openLabelDialog({
    labels: state.labels,
    actions: {
      create: createLabelAction,
      rename: renameLabelAction,
      recolor: recolorLabelAction,
      remove: deleteLabelAction,
      reloadLabels: reloadLabelsAction,
    },
    onClose: handleModalClosed,
  });
}

// ---------------------------------------------------------------------------
// Drag and drop
// ---------------------------------------------------------------------------

function columnElFromEvent(event, root) {
  if (root === els.inboxList) return els.inboxList;
  const target = event.target instanceof Element ? event.target : null;
  const cell = target ? target.closest('.day-cell') : null;
  return cell && els.weeks.contains(cell) ? cell : null;
}

function clearDropIndicators() {
  document.querySelectorAll('.drop-before, .drop-after, .drag-over').forEach((node) => {
    node.classList.remove('drop-before', 'drop-after', 'drag-over');
  });
}

function findDropTarget(columnEl, clientY) {
  const cards = [...columnEl.querySelectorAll('.card')];
  for (const card of cards) {
    const rect = card.getBoundingClientRect();
    if (clientY < rect.top + rect.height / 2) {
      return { targetId: card.dataset.taskId, place: 'before' };
    }
  }
  return { targetId: null, place: 'end' };
}

function paintDropIndicator(columnEl, drop, draggedId) {
  clearDropIndicators();
  if (drop.targetId) {
    if (drop.targetId === draggedId) return; // hovering over itself: no-op
    const targetCard = [...columnEl.querySelectorAll('.card')].find((c) => c.dataset.taskId === drop.targetId);
    if (targetCard) {
      targetCard.classList.add(drop.place === 'after' ? 'drop-after' : 'drop-before');
      return;
    }
  }
  columnEl.classList.add('drag-over');
}

function onDragStart(event) {
  const drag = state.drag;
  void drag;
  if (state.modalOpen) {
    event.preventDefault();
    return;
  }
  const origin = state.dragPointerTarget;
  state.dragPointerTarget = null;
  const card = event.target instanceof Element ? event.target.closest('.card') : null;
  if (!card) return;
  // `dragstart` fires on the draggable card, so check the pointer origin for
  // buttons (such as the done checkbox) to avoid starting a card drag from them.
  if (
    (origin && origin instanceof Element && origin.closest('button, a, input, textarea')) ||
    (event.target instanceof Element && event.target.closest('button'))
  ) {
    event.preventDefault();
    return;
  }
  const task = state.tasks.get(card.dataset.taskId);
  if (!task) return;
  state.drag = { taskId: task.id, fromKey: columnKeyOf(task), overKey: null, targetId: null, place: 'end' };
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move';
    try {
      event.dataTransfer.setData('text/plain', task.id);
    } catch {
      /* some browsers restrict custom data */
    }
    try {
      event.dataTransfer.setDragImage(card, 24, 20);
    } catch {
      /* optional */
    }
  }
  document.body.classList.add('is-dragging');
  requestAnimationFrame(() => {
    if (state.drag && state.drag.taskId === task.id) card.classList.add('dragging');
  });
}

function onDragOver(event) {
  const drag = state.drag;
  if (!drag) return;
  const columnEl = columnElFromEvent(event, event.currentTarget);
  if (!columnEl) return;
  event.preventDefault();
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
  const toKey = columnEl.dataset.column;
  const drop = findDropTarget(columnEl, event.clientY);
  if (drag.overKey === toKey && drag.targetId === drop.targetId && drag.place === drop.place) return;
  drag.overKey = toKey;
  drag.targetId = drop.targetId;
  drag.place = drop.place;
  paintDropIndicator(columnEl, drop, drag.taskId);
}

function onDragLeave(event) {
  if (!state.drag) return;
  const root = event.currentTarget;
  const next = event.relatedTarget;
  if (next instanceof Node && root.contains(next)) return;
  // Leaving the board root entirely: clear visuals, drag itself stays alive so
  // the user can come back.
  clearDropIndicators();
  state.drag.overKey = null;
  state.drag.targetId = null;
}

function finishDrag() {
  const wasDragging = Boolean(state.drag);
  state.drag = null;
  document.body.classList.remove('is-dragging');
  document.querySelectorAll('.card.dragging').forEach((node) => node.classList.remove('dragging'));
  clearDropIndicators();
  if (wasDragging) {
    state.suppressClickUntil = Date.now() + 250;
    kickRefresh();
  }
}

function onDragEnd() {
  if (!state.drag) return;
  finishDrag();
}

function onDrop(event) {
  const drag = state.drag;
  if (!drag) return;
  const columnEl = columnElFromEvent(event, event.currentTarget);
  if (columnEl) event.preventDefault();
  if (!columnEl) {
    finishDrag();
    return;
  }
  const toKey = columnEl.dataset.column;
  const drop = findDropTarget(columnEl, event.clientY);
  const { taskId } = drag;
  finishDrag();
  performMove(taskId, toKey, drop.targetId, drop.place);
}

async function performMove(taskId, toKey, targetId, place) {
  const snapshot = { tasks: state.tasks, columns: state.columns };
  const plan = planOptimisticMove(
    { tasks: state.tasks, columns: state.columns },
    { taskId, toKey, targetId, place },
  );
  if (!plan) return;

  state.pendingOps += 1;
  state.mutationGen += 1;
  state.tasks = plan.view.tasks;
  state.columns = plan.view.columns;
  if (state.density === 'compact' && visibleIds(toKey).length > COMPACT_LIMIT) {
    state.expanded.add(toKey);
  }
  renderBoardPreservingScroll();

  try {
    const updated = await api.patchTask(taskId, plan.request);
    state.tasks = new Map(state.tasks).set(taskId, updated);
  } catch (err) {
    state.tasks = snapshot.tasks;
    state.columns = snapshot.columns;
    toast(`移动失败：${err && err.message ? err.message : '未知错误'}`, 'error');
    state.pendingRefresh = true;
  } finally {
    state.pendingOps -= 1;
    renderBoardPreservingScroll();
    kickRefresh();
  }
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

function onBoardClick(event) {
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return;

  const more = target.closest('[data-more]');
  if (more) {
    event.stopPropagation();
    state.expanded.add(more.dataset.more);
    renderBoardPreservingScroll();
    return;
  }
  const less = target.closest('[data-less]');
  if (less) {
    event.stopPropagation();
    state.expanded.delete(less.dataset.less);
    renderBoardPreservingScroll();
    return;
  }
  const addBtn = target.closest('[data-add]');
  if (addBtn) {
    event.stopPropagation();
    openCreate(addBtn.dataset.add);
    return;
  }
  const card = target.closest('.card');
  if (!card) return;
  if (Date.now() < state.suppressClickUntil) return;
  const taskId = card.dataset.taskId;
  if (target.closest('.card-check')) {
    event.stopPropagation();
    const task = state.tasks.get(taskId);
    if (task) toggleDone(taskId, !task.done);
    return;
  }
  openEdit(taskId);
}

function onBoardDblClick(event) {
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return;
  const cell = target.closest('.day-cell');
  if (!cell) return;
  if (target.closest('.card, button, a, input, textarea')) return;
  openCreate(cell.dataset.date);
}

function onBoardKeydown(event) {
  if (event.key !== 'Enter' && event.key !== ' ') return;
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return;
  if (target.classList.contains('more-btn')) {
    event.preventDefault();
    target.click();
    return;
  }
  if (target.closest('button, a, input, textarea')) return;
  if (target.classList.contains('card')) {
    event.preventDefault();
    openEdit(target.dataset.taskId);
  }
}

function toggleLabelFilter(name) {
  if (state.filterLabels.has(name)) state.filterLabels.delete(name);
  else state.filterLabels.add(name);
  if (state.filterLabels.size > 0) state.expanded.clear();
  renderLabels();
  renderBoardPreservingScroll();
}

function clearLabelFilter() {
  if (state.filterLabels.size === 0) return;
  state.filterLabels.clear();
  renderLabels();
  renderBoardPreservingScroll();
}

function setDensity(mode) {
  if (mode !== 'compact' && mode !== 'comfort') return;
  if (state.density === mode) return;
  state.density = mode;
  savePrefs();
  renderControls();
  renderBoardPreservingScroll();
}

function setWeekends(show) {
  const next = Boolean(show);
  if (state.weekends === next) return;
  state.weekends = next;
  savePrefs();
  renderControls();
  renderWeekdayHead();
  renderWeeks();
  updatePeriodFromScroll();
  maybeLoadMore();
}

function onGlobalKeydown(event) {
  if (event.defaultPrevented) return;
  if (state.modalOpen) return;
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  const target = event.target;
  if (target instanceof HTMLElement) {
    if (target.isContentEditable) return;
    if (/^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
  }
  switch (event.key) {
    case 'n':
    case 'N':
      event.preventDefault();
      openCreate(null);
      break;
    case 't':
    case 'T':
      event.preventDefault();
      goToday();
      break;
    case 'd':
    case 'D':
      event.preventDefault();
      setDensity(state.density === 'comfort' ? 'compact' : 'comfort');
      break;
    case 'l':
    case 'L':
      event.preventDefault();
      openLabels();
      break;
    case '/':
      event.preventDefault();
      openArchive();
      break;
    default:
      break;
  }
}

function setupEdgeLoadObserver() {
  if (!('IntersectionObserver' in window)) return;
  const observer = new IntersectionObserver((entries) => {
    if (!state.loadedOnce) return;
    const bottom = entries.find((entry) => entry.target === els.edgeBottom);
    const top = entries.find((entry) => entry.target === els.edgeTop);
    if (bottom && bottom.isIntersecting) {
      extendWeeks('bottom');
    } else if (top && top.isIntersecting) {
      extendWeeks('top');
    }
  }, { root: els.scroll, rootMargin: '380px 0px' });
  observer.observe(els.edgeTop);
  observer.observe(els.edgeBottom);
}

function bindEvents() {
  els.btnToday.addEventListener('click', () => {
    goToday();
  });
  els.monthPrev.addEventListener('click', () => {
    goMonth(-1);
  });
  els.monthNext.addEventListener('click', () => {
    goMonth(1);
  });
  els.densityToggle.addEventListener('click', (event) => {
    const button = event.target instanceof Element ? event.target.closest('[data-density]') : null;
    if (button) setDensity(button.dataset.density);
  });
  els.btnWeekends.addEventListener('click', () => {
    setWeekends(!state.weekends);
  });
  els.btnArchive.addEventListener('click', () => {
    openArchive();
  });
  els.btnLabels.addEventListener('click', () => {
    openLabels();
  });
  els.btnNew.addEventListener('click', () => {
    openCreate(null);
  });
  els.labelFilter.addEventListener('click', (event) => {
    const target = event.target instanceof Element ? event.target : null;
    if (!target) return;
    if (target.closest('[data-label-clear]')) {
      clearLabelFilter();
      return;
    }
    const chip = target.closest('[data-label]');
    if (chip) toggleLabelFilter(chip.dataset.label);
  });
  els.inboxToggle.addEventListener('click', () => {
    setInboxCollapsed(!state.inboxCollapsed);
  });
  els.quickAddForm.addEventListener('submit', quickAdd);

  els.scroll.addEventListener('scroll', onBoardScroll, { passive: true });

  for (const [root, handler] of [
    [els.weeks, onBoardClick],
    [els.inboxList, onBoardClick],
  ]) {
    root.addEventListener('click', handler);
    root.addEventListener('keydown', onBoardKeydown);
  }
  els.weeks.addEventListener('dblclick', onBoardDblClick);

  for (const root of [els.weeks, els.inboxList]) {
    root.addEventListener('pointerdown', (event) => {
      state.dragPointerTarget = event.target instanceof Element ? event.target : null;
    });
    root.addEventListener('dragstart', onDragStart);
    root.addEventListener('dragover', onDragOver);
    root.addEventListener('dragleave', onDragLeave);
    root.addEventListener('drop', onDrop);
  }
  document.addEventListener('dragend', onDragEnd);

  document.addEventListener('keydown', onGlobalKeydown);

  window.addEventListener('resize', () => {
    updatePeriodFromScroll();
  });
  setupEdgeLoadObserver();
}

let lastTickAt = 0;
async function backgroundTick() {
  if (document.hidden) return;
  const now = Date.now();
  // Coalesce focus + visibilitychange (and polls) into at most one fetch per second.
  if (now - lastTickAt < 1000) return;
  lastTickAt = now;
  const todayNow = dates.todayDay();
  if (todayNow !== state.today) {
    state.today = todayNow;
    ensureTodayInWeeks();
  }
  await refreshAll({ silent: true });
  if (!state.drag) {
    renderWeekdayHead();
    updatePeriodFromScroll();
  }
}

function startTimers() {
  setInterval(() => {
    backgroundTick(false);
  }, POLL_MS);
  window.addEventListener('focus', () => {
    backgroundTick();
  });
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') backgroundTick(true);
  });
}

// ---------------------------------------------------------------------------
// Boot
// ---------------------------------------------------------------------------

async function init() {
  loadPrefs();
  buildShell();
  bindEvents();

  const currentWeek = dates.weekStart(state.today);
  state.weeks = [];
  for (let i = -INITIAL_WEEKS_BEFORE; i <= INITIAL_WEEKS_AFTER; i += 1) state.weeks.push(currentWeek + i * 7);

  renderControls();
  renderInboxCollapsed();
  renderWeekdayHead();
  renderInbox();
  renderWeeks();
  updatePeriodFromScroll();
  startTimers();
  markProgrammaticScroll();

  await refreshAll({ silent: false });
  scrollToToday();
  requestAnimationFrame(() => {
    updatePeriodFromScroll();
  });
}

init();
