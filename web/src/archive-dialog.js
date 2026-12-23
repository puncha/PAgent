// Archive browser: search archived tasks (title + notes), restore or delete.
import { api } from './api.js';
import { toast } from './toast.js';

function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value == null || value === false) continue;
    if (key === 'class') el.className = value;
    else if (key === 'dataset') Object.assign(el.dataset, value);
    else if (key === 'style' && typeof value === 'object') {
      for (const [prop, val] of Object.entries(value)) {
        if (prop.startsWith('--')) el.style.setProperty(prop, val);
        else el.style[prop] = val;
      }
    } else if (key === 'value' || key === 'checked' || key === 'disabled' || key === 'hidden' || key === 'textContent') {
      el[key] = value;
    } else if (key.startsWith('on') && typeof value === 'function') {
      el.addEventListener(key.slice(2).toLowerCase(), value);
    } else {
      el.setAttribute(key, value === true ? '' : String(value));
    }
  }
  for (const child of children.flat()) {
    if (child == null || child === false) continue;
    el.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return el;
}

function formatStamp(iso) {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return String(iso);
  const pad = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function snippetOf(notes) {
  const text = String(notes || '')
    .replace(/[#>*`_~\-[\]]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  return text.length > 72 ? `${text.slice(0, 72)}…` : text;
}

export function openArchiveDialog(options = {}) {
  const previousFocus = document.activeElement;
  let closed = false;
  let tasks = [];
  let loading = true;
  let loadError = '';
  let seq = 0;
  let debounceTimer = null;
  let armedId = null;
  let armTimer = null;
  const busyIds = new Set();

  const countEl = h('span', { class: 'archive-count', 'aria-live': 'polite' });
  const searchInput = h('input', {
    type: 'search',
    class: 'archive-search-input',
    placeholder: '搜索归档任务的标题和备注…',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': '搜索归档任务',
  });
  const clearSearchBtn = h('button', {
    type: 'button',
    class: 'icon-btn archive-search-clear',
    'aria-label': '清空搜索',
    title: '清空搜索',
    hidden: true,
  }, '×');
  const listEl = h('div', { class: 'archive-list', role: 'list', 'aria-busy': 'true' });
  const statusEl = h('p', { class: 'archive-status', role: 'status', hidden: true });

  function setStatus(message) {
    statusEl.textContent = message || '';
    statusEl.hidden = !message;
  }

  const searchRow = h(
    'div',
    { class: 'archive-search' },
    h('span', { class: 'archive-search-icon', 'aria-hidden': 'true' }, '⌕'),
    searchInput,
    clearSearchBtn,
    countEl,
  );

  const dialog = h(
    'div',
    { class: 'dialog archive-dialog', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'archive-dialog-title' },
    h(
      'header',
      { class: 'dialog-head' },
      h(
        'div',
        {},
        h('div', { class: 'eyebrow' }, 'PAgent · 档案'),
        h('h2', { id: 'archive-dialog-title', class: 'dialog-title' }, '归档'),
      ),
      h('button', { type: 'button', class: 'icon-btn dialog-close', dataset: { act: 'close' }, 'aria-label': '关闭', title: '关闭（Esc）' }, '×'),
    ),
    searchRow,
    statusEl,
    listEl,
  );
  const overlay = h('div', { class: 'modal-overlay', dataset: { modal: 'archive' } }, dialog);

  function resetArm() {
    if (armTimer) {
      clearTimeout(armTimer);
      armTimer = null;
    }
    armedId = null;
  }

  function render() {
    listEl.setAttribute('aria-busy', String(loading));
    if (loading) {
      countEl.textContent = '搜索中…';
    } else if (loadError) {
      countEl.textContent = '';
    } else {
      countEl.textContent = `${tasks.length} 条`;
    }
    clearSearchBtn.hidden = !searchInput.value;

    if (loading && tasks.length === 0) {
      listEl.replaceChildren(h('p', { class: 'archive-empty' }, '正在翻找档案…'));
      return;
    }
    if (loadError) {
      listEl.replaceChildren(
        h(
          'div',
          { class: 'archive-empty archive-failed', role: 'alert' },
          h('p', {}, `加载归档失败：${loadError}`),
          h('button', { type: 'button', class: 'btn btn-small', dataset: { act: 'retry' } }, '重试'),
        ),
      );
      return;
    }
    if (tasks.length === 0) {
      const query = searchInput.value.trim();
      listEl.replaceChildren(
        h(
          'div',
          { class: 'archive-empty' },
          h('p', { class: 'archive-empty-title' }, query ? '没有找到匹配的归档任务' : '归档还是空的'),
          h('p', { class: 'archive-empty-sub' }, query ? '换个关键词试试，标题和备注都会被搜索。' : '在任务编辑弹窗里点“归档”，任务就会收进这里。'),
        ),
      );
      return;
    }
    listEl.replaceChildren(...tasks.map(renderItem));
  }

  function renderItem(task) {
    const busy = busyIds.has(task.id);
    const armed = armedId === task.id;
    const dateText = task.date ? task.date : 'Inbox';
    const meta = [dateText];
    if (task.done) meta.push('已完成');
    if (task.updated_at) meta.push(`更新于 ${formatStamp(task.updated_at)}`);
    const snippet = snippetOf(task.notes);

    const restoreBtn = h(
      'button',
      { type: 'button', class: 'btn btn-small', dataset: { action: 'restore', id: task.id }, disabled: busy, title: '恢复到原日期列末尾' },
      '恢复',
    );
    const deleteBtn = h(
      'button',
      {
        type: 'button',
        class: `btn btn-small btn-danger${armed ? ' confirming' : ''}`,
        dataset: { action: 'delete', id: task.id },
        disabled: busy,
        title: '永久删除（文件移入 .pagent/trash/）',
      },
      armed ? '确认删除？' : '删除',
    );

    return h(
      'article',
      { class: `archive-item${busy ? ' is-busy' : ''}`, role: 'listitem', dataset: { id: task.id } },
      h(
        'div',
        { class: 'archive-main' },
        h(
          'div',
          { class: 'archive-title-row' },
          h('span', { class: `archive-title${task.done ? ' done' : ''}` }, task.title),
          task.done ? h('span', { class: 'pill pill-done' }, '已完成') : null,
        ),
        h('div', { class: 'archive-meta' }, meta.join(' · ')),
        task.labels && task.labels.length
          ? h(
              'div',
              { class: 'archive-labels' },
              ...task.labels.map((name) =>
                h(
                  'span',
                  { class: 'archive-label' },
                  h('i', { style: { background: options.colorOf ? options.colorOf(name) : 'var(--rule-strong)' }, 'aria-hidden': 'true' }),
                  name,
                ),
              ),
            )
          : null,
        snippet ? h('p', { class: 'archive-snippet' }, snippet) : null,
      ),
      h('div', { class: 'archive-actions' }, restoreBtn, deleteBtn),
    );
  }

  async function load() {
    const mySeq = ++seq;
    loading = true;
    loadError = '';
    render();
    try {
      const query = searchInput.value.trim();
      const response = await api.archive(query);
      if (mySeq !== seq || closed) return;
      tasks = Array.isArray(response && response.tasks) ? response.tasks : [];
      loading = false;
      render();
    } catch (err) {
      if (mySeq !== seq || closed) return;
      loading = false;
      loadError = err && err.message ? err.message : '未知错误';
      render();
    }
  }

  function scheduleLoad() {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      load();
    }, 180);
  }

  async function restore(task, button) {
    if (busyIds.has(task.id)) return;
    busyIds.add(task.id);
    resetArm();
    setStatus('');
    if (button) button.disabled = true;
    render();
    try {
      const restoredTask = await api.patchTask(task.id, { archived: false });
      busyIds.delete(task.id);
      // The server change succeeded even if the dialog was closed mid-request;
      // still notify the board so it does not stay stale.
      if (!closed) {
        tasks = tasks.filter((t) => t.id !== task.id);
        render();
      }
      if (typeof options.onRestored === 'function') {
        try {
          await options.onRestored(restoredTask || { ...task, archived: false });
        } catch (err) {
          console.error(err);
        }
      }
    } catch (err) {
      busyIds.delete(task.id);
      if (closed) return;
      render();
      const message = err && err.message ? err.message : '恢复失败';
      setStatus(`恢复失败：${message}`);
      toast(`恢复失败：${message}`, 'error');
    }
  }

  async function remove(task) {
    if (busyIds.has(task.id)) return;
    busyIds.add(task.id);
    resetArm();
    setStatus('');
    render();
    try {
      await api.deleteTask(task.id);
      busyIds.delete(task.id);
      if (!closed) {
        tasks = tasks.filter((t) => t.id !== task.id);
        render();
      }
      if (typeof options.onDeleted === 'function') {
        try {
          await options.onDeleted(task);
        } catch (err) {
          console.error(err);
        }
      }
    } catch (err) {
      busyIds.delete(task.id);
      if (closed) return;
      render();
      const message = err && err.message ? err.message : '删除失败';
      setStatus(`删除失败：${message}`);
      toast(`删除失败：${message}`, 'error');
    }
  }

  listEl.addEventListener('click', (event) => {
    const retry = event.target.closest('[data-act="retry"]');
    if (retry) {
      load();
      return;
    }
    const btn = event.target.closest('[data-action]');
    if (!btn) return;
    const task = tasks.find((t) => t.id === btn.dataset.id);
    if (!task) return;
    if (btn.dataset.action === 'restore') {
      restore(task, btn);
    } else if (btn.dataset.action === 'delete') {
      if (armedId !== task.id) {
        resetArm();
        armedId = task.id;
        armTimer = setTimeout(() => {
          armTimer = null;
          armedId = null;
          render();
        }, 4000);
        render();
        const again = listEl.querySelector(`[data-action="delete"][data-id="${task.id}"]`);
        if (again) again.focus();
      } else {
        resetArm();
        remove(task);
      }
    }
  });

  searchInput.addEventListener('input', () => {
    clearSearchBtn.hidden = !searchInput.value;
    scheduleLoad();
  });
  clearSearchBtn.addEventListener('click', () => {
    searchInput.value = '';
    clearSearchBtn.hidden = true;
    searchInput.focus();
    scheduleLoad();
  });

  function onDocumentKeydown(event) {
    if (event.key === 'Tab') {
      const focusables = [
        ...dialog.querySelectorAll(
          'button:not([disabled]), input:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])',
        ),
      ].filter((el) => !el.closest('[hidden]'));
      if (!focusables.length) return;
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
    }
  }

  function close() {
    if (closed) return;
    closed = true;
    if (debounceTimer) clearTimeout(debounceTimer);
    resetArm();
    document.removeEventListener('keydown', onDocumentKeydown, true);
    overlay.remove();
    document.body.classList.remove('modal-open');
    if (previousFocus && previousFocus.isConnected && typeof previousFocus.focus === 'function') {
      try {
        previousFocus.focus({ preventScroll: true });
      } catch {
        /* ignore */
      }
    }
    if (typeof options.onClose === 'function') {
      try {
        options.onClose();
      } catch (err) {
        console.error(err);
      }
    }
  }

  dialog.querySelector('.dialog-close').addEventListener('click', close);
  overlay.addEventListener('mousedown', (event) => {
    if (event.target === overlay) close();
  });

  document.body.appendChild(overlay);
  document.body.classList.add('modal-open');
  document.addEventListener('keydown', onDocumentKeydown, true);

  searchInput.focus();
  render();
  load();

  return { close, element: overlay };
}
