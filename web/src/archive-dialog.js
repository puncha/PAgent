// Archive and trash browser: search archived tasks (title + notes), restore or
// delete them; switch to the trash tab to restore deleted files or empty it.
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
  let activeTab = 'archive';
  let tasks = [];
  let loading = true;
  let loadError = '';
  let trashEntries = [];
  let trashLoading = true;
  let trashError = '';
  let seq = 0;
  let debounceTimer = null;
  let armedId = null;
  let armTimer = null;
  const busyIds = new Set();
  const trashBusy = new Set();
  let trashArmed = false;
  let trashArmTimer = null;
  let trashPurgeBusy = false;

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
  const listEl = h('div', { class: 'archive-list', id: 'archive-list', role: 'list', 'aria-busy': 'true' });
  const statusEl = h('p', { class: 'archive-status', role: 'status', hidden: true });

  const tabArchive = h(
    'button',
    {
      type: 'button',
      class: 'archive-tab',
      role: 'tab',
      id: 'archive-tab-archive',
      'aria-controls': 'archive-list',
      'aria-selected': 'true',
      dataset: { tab: 'archive' },
    },
    '归档',
  );
  const tabTrash = h(
    'button',
    {
      type: 'button',
      class: 'archive-tab',
      role: 'tab',
      id: 'archive-tab-trash',
      'aria-controls': 'archive-list',
      'aria-selected': 'false',
      dataset: { tab: 'trash' },
    },
    '回收站',
  );
  const tabsEl = h(
    'div',
    { class: 'archive-tabs', role: 'tablist', 'aria-label': '归档与回收站' },
    tabArchive,
    tabTrash,
  );

  const purgeBtn = h(
    'button',
    {
      type: 'button',
      class: 'btn btn-small btn-danger archive-purge-btn',
      dataset: { action: 'purge-trash' },
      title: '永久删除回收站中的所有文件',
    },
    '清空回收站',
  );
  const trashBar = h(
    'div',
    { class: 'archive-trash-bar', hidden: true },
    h('span', { class: 'archive-trash-hint' }, '清空回收站是永久操作，无法撤销。'),
    purgeBtn,
  );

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
    tabsEl,
    searchRow,
    trashBar,
    statusEl,
    listEl,
  );
  const overlay = h('div', { class: 'modal-overlay', dataset: { modal: 'archive' } }, dialog);

  function resetArchiveArm() {
    if (armTimer) {
      clearTimeout(armTimer);
      armTimer = null;
    }
    armedId = null;
  }

  function resetTrashArm() {
    if (trashArmTimer) {
      clearTimeout(trashArmTimer);
      trashArmTimer = null;
    }
    trashArmed = false;
  }

  function resetAllArms() {
    resetArchiveArm();
    resetTrashArm();
  }

  function updateTabUi() {
    const isTrash = activeTab === 'trash';
    tabArchive.setAttribute('aria-selected', String(!isTrash));
    tabArchive.classList.toggle('active', !isTrash);
    tabTrash.setAttribute('aria-selected', String(isTrash));
    tabTrash.classList.toggle('active', isTrash);
    trashBar.hidden = !isTrash;
    searchInput.placeholder = isTrash
      ? '搜索回收站文件的标题、备注和文件名…'
      : '搜索归档任务的标题和备注…';
    searchInput.setAttribute('aria-label', isTrash ? '搜索回收站' : '搜索归档任务');
  }

  function visibleTrash() {
    const query = searchInput.value.trim().toLowerCase();
    if (!query) return trashEntries;
    return trashEntries.filter((entry) =>
      [entry.title, entry.notes, entry.name].some((value) => String(value || '').toLowerCase().includes(query)),
    );
  }

  function render() {
    updateTabUi();
    const isTrash = activeTab === 'trash';
    const isLoading = isTrash ? trashLoading : loading;
    const error = isTrash ? trashError : loadError;
    const shownTrash = isTrash ? visibleTrash() : [];
    const shownCount = isTrash ? shownTrash.length : tasks.length;

    purgeBtn.textContent = trashArmed ? '确认清空？' : '清空回收站';
    purgeBtn.classList.toggle('confirming', trashArmed);
    purgeBtn.disabled = trashPurgeBusy || trashLoading || trashEntries.length === 0;

    listEl.setAttribute('aria-busy', String(isLoading));
    if (isLoading) {
      countEl.textContent = isTrash ? '读取中…' : '搜索中…';
    } else if (error) {
      countEl.textContent = '';
    } else {
      countEl.textContent = `${shownCount} 条`;
    }
    clearSearchBtn.hidden = !searchInput.value;

    const hasItems = isTrash ? trashEntries.length > 0 : tasks.length > 0;
    if (isLoading && !hasItems) {
      listEl.replaceChildren(h('p', { class: 'archive-empty' }, isTrash ? '正在查看回收站…' : '正在翻找档案…'));
      return;
    }
    if (error) {
      listEl.replaceChildren(
        h(
          'div',
          { class: 'archive-empty archive-failed', role: 'alert' },
          h('p', {}, `${isTrash ? '加载回收站' : '加载归档'}失败：${error}`),
          h('button', { type: 'button', class: 'btn btn-small', dataset: { act: 'retry' } }, '重试'),
        ),
      );
      return;
    }
    if (isTrash) {
      if (shownTrash.length === 0) {
        const query = searchInput.value.trim();
        const filtering = query && trashEntries.length > 0;
        listEl.replaceChildren(
          h(
            'div',
            { class: 'archive-empty' },
            h('p', { class: 'archive-empty-title' }, filtering ? '没有找到匹配的回收站文件' : '回收站是空的'),
            h(
              'p',
              { class: 'archive-empty-sub' },
              filtering
                ? '换个关键词试试，标题、备注和文件名都会被搜索。'
                : '删除任务后文件会暂存在这里，可以恢复或清空。',
            ),
          ),
        );
        return;
      }
      listEl.replaceChildren(...shownTrash.map(renderTrashItem));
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

  function renderTrashItem(entry) {
    const busy = trashBusy.has(entry.name);
    const valid = entry.valid !== false;
    const title = entry.title || entry.name;
    const dateText = entry.date ? entry.date : 'Inbox';
    const meta = [dateText];
    if (entry.archived) meta.push('已归档');
    if (entry.done) meta.push('已完成');
    if (entry.updated_at) meta.push(`更新于 ${formatStamp(entry.updated_at)}`);
    const snippet = snippetOf(entry.notes);

    const restoreBtn = h(
      'button',
      {
        type: 'button',
        class: 'btn btn-small',
        dataset: { action: 'restore', id: entry.name },
        disabled: busy || !valid,
        title: valid ? '恢复到原日期列末尾' : entry.error || '不是有效的任务文件',
      },
      '恢复',
    );

    return h(
      'article',
      {
        class: `archive-item${busy ? ' is-busy' : ''}${valid ? '' : ' is-invalid'}`,
        role: 'listitem',
        dataset: { name: entry.name },
        title: entry.trash_path || entry.name,
      },
      h(
        'div',
        { class: 'archive-main' },
        h(
          'div',
          { class: 'archive-title-row' },
          h('span', { class: `archive-title${entry.done ? ' done' : ''}` }, title),
          entry.done ? h('span', { class: 'pill pill-done' }, '已完成') : null,
          entry.archived ? h('span', { class: 'pill' }, '已归档') : null,
          valid ? null : h('span', { class: 'pill' }, '无效'),
        ),
        h(
          'div',
          { class: 'archive-meta' },
          valid ? meta.join(' · ') : `无法恢复：${entry.error || '不是有效的任务文件'}`,
        ),
        entry.labels && entry.labels.length
          ? h(
              'div',
              { class: 'archive-labels' },
              ...entry.labels.map((name) =>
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
      h('div', { class: 'archive-actions' }, restoreBtn),
    );
  }

  async function load() {
    const mySeq = ++seq;
    const tab = activeTab;
    const query = searchInput.value.trim();
    if (tab === 'archive') {
      loading = true;
      loadError = '';
    } else {
      trashLoading = true;
      trashError = '';
    }
    render();
    try {
      if (tab === 'archive') {
        const response = await api.archive(query);
        if (mySeq !== seq || closed || activeTab !== 'archive') return;
        tasks = Array.isArray(response && response.tasks) ? response.tasks : [];
        loading = false;
        render();
      } else {
        const response = await api.trash();
        if (mySeq !== seq || closed || activeTab !== 'trash') return;
        trashEntries = Array.isArray(response && response.entries) ? response.entries : [];
        trashLoading = false;
        render();
      }
    } catch (err) {
      if (mySeq !== seq || closed) return;
      const message = err && err.message ? err.message : '未知错误';
      if (tab === 'archive') {
        loading = false;
        loadError = message;
      } else {
        trashLoading = false;
        trashError = message;
      }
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

  function setActiveTab(tab) {
    if (tab !== 'archive' && tab !== 'trash') return;
    if (tab === activeTab) return;
    resetAllArms();
    activeTab = tab;
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    searchInput.value = '';
    clearSearchBtn.hidden = true;
    setStatus('');
    render();
    load();
    searchInput.focus();
  }

  async function restore(task, button) {
    if (busyIds.has(task.id)) return;
    busyIds.add(task.id);
    resetArchiveArm();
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

  async function restoreFromTrash(entry, button) {
    if (trashBusy.has(entry.name)) return;
    trashBusy.add(entry.name);
    resetTrashArm();
    setStatus('');
    if (button) button.disabled = true;
    render();
    try {
      const restoredTask = await api.restoreTrash(entry.name);
      trashBusy.delete(entry.name);
      if (!closed) {
        trashEntries = trashEntries.filter((e) => e.name !== entry.name);
        render();
      }
      if (typeof options.onTrashRestored === 'function') {
        try {
          await options.onTrashRestored(restoredTask || { ...entry, archived: false });
        } catch (err) {
          console.error(err);
        }
      }
    } catch (err) {
      trashBusy.delete(entry.name);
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
    resetArchiveArm();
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

  async function purgeTrash() {
    if (trashPurgeBusy) return;
    const purgedCount = trashEntries.length;
    trashPurgeBusy = true;
    setStatus('');
    render();
    try {
      await api.purgeTrash();
      trashPurgeBusy = false;
      if (!closed) {
        trashEntries = [];
        render();
      }
      if (typeof options.onTrashPurged === 'function') {
        try {
          await options.onTrashPurged(purgedCount);
        } catch (err) {
          console.error(err);
        }
      }
    } catch (err) {
      trashPurgeBusy = false;
      if (closed) return;
      render();
      const message = err && err.message ? err.message : '清空失败';
      setStatus(`清空失败：${message}`);
      toast(`清空失败：${message}`, 'error');
    }
  }

  tabsEl.addEventListener('click', (event) => {
    const button = event.target instanceof Element ? event.target.closest('[data-tab]') : null;
    if (button) setActiveTab(button.dataset.tab);
  });
  tabsEl.addEventListener('keydown', (event) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault();
    const next = activeTab === 'archive' ? 'trash' : 'archive';
    setActiveTab(next);
    (next === 'trash' ? tabTrash : tabArchive).focus();
  });

  purgeBtn.addEventListener('click', () => {
    if (purgeBtn.disabled) return;
    if (!trashArmed) {
      resetTrashArm();
      trashArmed = true;
      trashArmTimer = setTimeout(() => {
        trashArmTimer = null;
        trashArmed = false;
        if (!closed) render();
      }, 4000);
      render();
      purgeBtn.focus();
    } else {
      resetTrashArm();
      purgeTrash();
    }
  });

  listEl.addEventListener('click', (event) => {
    const retry = event.target.closest('[data-act="retry"]');
    if (retry) {
      load();
      return;
    }
    const btn = event.target.closest('[data-action]');
    if (!btn) return;
    if (activeTab === 'trash') {
      const entry = trashEntries.find((e) => e.name === btn.dataset.id);
      if (!entry) return;
      if (btn.dataset.action === 'restore') restoreFromTrash(entry, btn);
      return;
    }
    const task = tasks.find((t) => t.id === btn.dataset.id);
    if (!task) return;
    if (btn.dataset.action === 'restore') {
      restore(task, btn);
    } else if (btn.dataset.action === 'delete') {
      if (armedId !== task.id) {
        resetArchiveArm();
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
        resetArchiveArm();
        remove(task);
      }
    }
  });

  function onSearchInput() {
    clearSearchBtn.hidden = !searchInput.value;
    if (activeTab === 'trash') {
      render();
    } else {
      scheduleLoad();
    }
  }

  searchInput.addEventListener('input', onSearchInput);
  clearSearchBtn.addEventListener('click', () => {
    searchInput.value = '';
    clearSearchBtn.hidden = true;
    searchInput.focus();
    if (activeTab === 'trash') render();
    else scheduleLoad();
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
    resetAllArms();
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
