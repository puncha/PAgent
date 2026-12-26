// Task create / edit modal. Handles its own API calls and reports results
// through callbacks; the board stays responsible for refreshing its state.
import { api } from './api.js';
import { contrastInk, NEUTRAL_LABEL_COLOR, normalizeLabelToken } from './labels.js';
import { renderMarkdown } from './markdown.js';
import { toast } from './toast.js';

const PRIORITIES = [
  { value: 0, name: '无', mark: '' },
  { value: 1, name: '低', mark: '!' },
  { value: 2, name: '中', mark: '!!' },
  { value: 3, name: '高', mark: '!!!' },
];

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

/** Copy text with the async Clipboard API when available, with a legacy fallback. */
async function copyTextToClipboard(text) {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      /* fall through to the legacy path */
    }
  }
  const previousFocus = document.activeElement;
  const helper = document.createElement('textarea');
  helper.value = text;
  helper.setAttribute('readonly', '');
  helper.setAttribute('aria-hidden', 'true');
  helper.style.position = 'fixed';
  helper.style.top = '0';
  helper.style.left = '-9999px';
  helper.style.opacity = '0';
  document.body.appendChild(helper);
  helper.select();
  helper.setSelectionRange(0, text.length);
  let ok = false;
  try {
    ok = document.execCommand('copy');
  } catch {
    ok = false;
  }
  helper.remove();
  if (previousFocus && previousFocus.isConnected && typeof previousFocus.focus === 'function') {
    try {
      previousFocus.focus({ preventScroll: true });
    } catch {
      /* ignore */
    }
  }
  return ok;
}

export function openTaskDialog(options) {
  const { mode = 'edit', task = null, defaultDate = '', labels = [] } = options;
  const isEdit = mode === 'edit' && Boolean(task);

  const previousFocus = document.activeElement;
  let lastSavedId = isEdit ? task.id : null;
  const localLabels = new Map((labels || []).map((l) => [l.name, l.color]));
  let activeLabels = isEdit ? [...(task.labels || [])] : [];
  let priority = isEdit ? Number(task.priority) || 0 : 0;
  let done = isEdit ? Boolean(task.done) : false;
  let notesValue = isEdit ? String(task.notes ?? '') : '';
  let notesMode = notesValue.trim() ? 'preview' : 'edit';
  let busy = false;
  let deleteArmed = false;
  let deleteTimer = null;
  let copyResetTimer = null;
  let closed = false;

  // ----- DOM -----------------------------------------------------------
  const titleInput = h('input', {
    class: 'title-input',
    type: 'text',
    name: 'title',
    placeholder: '要做什么？',
    maxlength: '200',
    autocomplete: 'off',
    'aria-label': '标题',
    value: isEdit ? task.title : '',
  });

  const dateInput = h('input', {
    type: 'date',
    name: 'date',
    'aria-label': '日期',
    value: defaultDate || '',
  });
  const dateClear = h('button', { type: 'button', class: 'btn btn-small btn-ghost', dataset: { act: 'clear-date' } }, '移入 Inbox');
  const dateHint = h('span', { class: 'field-hint' });

  const timeInput = h('input', { type: 'time', name: 'time', step: '60', 'aria-label': '时间' });
  const timeClear = h('button', { type: 'button', class: 'btn btn-small btn-ghost', dataset: { act: 'clear-time' } }, '清除');

  const priorityButtons = PRIORITIES.map((p) =>
    h(
      'button',
      { type: 'button', class: 'prio-btn', role: 'radio', dataset: { priority: String(p.value) }, title: `优先级：${p.name}` },
      p.mark ? h('span', { class: 'prio-mark' }, p.mark) : h('span', { class: 'prio-mark prio-none' }, '—'),
      h('span', { class: 'prio-name' }, p.name),
    ),
  );
  const priorityGroup = h('div', { class: 'prio-group', role: 'radiogroup', 'aria-label': '优先级' }, priorityButtons);

  const doneInput = h('input', { type: 'checkbox', name: 'done' });
  doneInput.checked = done;
  const doneToggle = h('label', { class: 'done-toggle' }, doneInput, h('span', { class: 'done-box', 'aria-hidden': 'true' }), h('span', {}, '已完成'));

  const chipsBox = h('div', { class: 'label-chips', dataset: { role: 'label-chips' } });
  const labelInput = h('input', {
    type: 'text',
    class: 'label-input',
    placeholder: '添加标签后回车，如 work',
    autocomplete: 'off',
    'aria-label': '添加标签',
    maxlength: '80',
  });

  const previewPane = h('div', { class: 'notes-preview markdown-body', dataset: { role: 'notes-preview' } });
  const editPane = h('textarea', {
    class: 'notes-edit',
    rows: '8',
    placeholder: '支持 Markdown：列表、**加粗**、`代码`、[链接](https://…)、[[双链]]……',
    'aria-label': '备注（Markdown）',
  });
  editPane.value = notesValue;

  const tabPreview = h('button', { type: 'button', class: 'tab', role: 'tab', dataset: { notesTab: 'preview' } }, '预览');
  const tabEdit = h('button', { type: 'button', class: 'tab', role: 'tab', dataset: { notesTab: 'edit' } }, '编辑');
  const notesTabs = h('div', { class: 'tabs', role: 'tablist', 'aria-label': '备注视图' }, tabPreview, tabEdit);

  const errorBox = h('p', { class: 'form-error', role: 'alert', hidden: true });

  const form = h(
    'form',
    { class: 'dialog-body', novalidate: true },
    h('label', { class: 'title-field' }, h('span', { class: 'sr-only' }, '标题'), titleInput),
    h(
      'div',
      { class: 'form-grid' },
      h(
        'div',
        { class: 'field' },
        h('span', { class: 'field-label' }, '日期'),
        h('div', { class: 'field-row' }, dateInput, dateClear),
        dateHint,
      ),
      h(
        'div',
        { class: 'field' },
        h('span', { class: 'field-label' }, '时间 ', h('em', {}, '仅显示用')),
        h('div', { class: 'field-row' }, timeInput, timeClear),
      ),
      h('div', { class: 'field' }, h('span', { class: 'field-label' }, '优先级'), priorityGroup),
      h(
        'div',
        { class: 'field', dataset: { role: 'done-field' } },
        h('span', { class: 'field-label' }, '状态'),
        doneToggle,
      ),
      h(
        'div',
        { class: 'field field-wide' },
        h('span', { class: 'field-label' }, '标签'),
        chipsBox,
        labelInput,
      ),
      h(
        'div',
        { class: 'field field-wide' },
        h('div', { class: 'notes-head' }, h('span', { class: 'field-label' }, '备注'), notesTabs),
        previewPane,
        editPane,
      ),
    ),
    errorBox,
  );

  const archiveBtn = h('button', { type: 'button', class: 'btn btn-small', dataset: { act: 'archive' }, hidden: true }, '归档');
  const deleteBtn = h('button', { type: 'button', class: 'btn btn-small btn-danger', dataset: { act: 'delete' } }, '删除');
  const metaText = h(
    'button',
    {
      type: 'button',
      class: 'foot-meta',
      dataset: { role: 'meta' },
      title: isEdit ? `点击复制任务 ID：${task.id}\n文件：${task.path || ''}` : null,
      'aria-label': isEdit ? `复制任务 ID：${task.id}` : null,
    },
    isEdit ? task.id : '',
  );
  const footLeft = h('div', { class: 'foot-left' });
  if (isEdit) footLeft.append(archiveBtn, deleteBtn, metaText);

  const cancelBtn = h('button', { type: 'button', class: 'btn', dataset: { act: 'cancel' } }, '取消');
  const saveBtn = h('button', { type: 'button', class: 'btn btn-primary', dataset: { act: 'save' } }, isEdit ? '保存' : '创建');

  const dialog = h(
    'div',
    { class: 'dialog task-dialog', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'task-dialog-title' },
    h(
      'header',
      { class: 'dialog-head' },
      h(
        'div',
        {},
        h('div', { class: 'eyebrow' }, 'PAgent · 任务'),
        h('h2', { id: 'task-dialog-title', class: 'dialog-title' }, isEdit ? '编辑任务' : '新建任务'),
      ),
      h('button', { type: 'button', class: 'icon-btn dialog-close', dataset: { act: 'close' }, 'aria-label': '关闭', title: '关闭（Esc）' }, '×'),
    ),
    form,
    h('footer', { class: 'dialog-foot' }, footLeft, h('div', { class: 'foot-right' }, cancelBtn, saveBtn)),
  );
  const overlay = h('div', { class: 'modal-overlay', dataset: { modal: 'task' } }, dialog);

  if (isEdit) {
    archiveBtn.hidden = false;
    dateInput.value = task.date || '';
    timeInput.value = task.time || '';
  } else {
    doneToggle.closest('.field').hidden = true;
  }

  // ----- Render helpers -------------------------------------------------
  function showError(message) {
    errorBox.textContent = message;
    errorBox.hidden = false;
  }
  function clearError() {
    errorBox.textContent = '';
    errorBox.hidden = true;
  }

  function renderPriority() {
    for (const btn of priorityButtons) {
      const active = Number(btn.dataset.priority) === priority;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-checked', String(active));
      btn.tabIndex = active ? 0 : -1;
    }
  }

  function updateDateHint() {
    const empty = !dateInput.value;
    dateHint.textContent = empty ? '无日期 → 放进 Inbox' : '';
    dateClear.disabled = empty;
  }

  function renderLabelChips() {
    const names = [...new Set([...localLabels.keys(), ...activeLabels])].sort((a, b) => a.localeCompare(b, 'zh-Hans-CN'));
    if (names.length === 0) {
      chipsBox.replaceChildren(h('span', { class: 'chips-empty' }, '还没有标签，输入一个试试'));
      return;
    }
    chipsBox.replaceChildren(
      ...names.map((name) => {
        const active = activeLabels.includes(name);
        const color = localLabels.get(name) || NEUTRAL_LABEL_COLOR;
        return h(
          'button',
          {
            type: 'button',
            class: `chip${active ? ' active' : ''}`,
            'aria-pressed': String(active),
            dataset: { label: name },
            style: { '--chip-color': color, '--chip-ink': contrastInk(color) },
            title: active ? `移除标签 #${name}` : `添加标签 #${name}`,
          },
          h('i', { class: 'chip-dot', 'aria-hidden': 'true' }),
          h('span', {}, name),
          active ? h('span', { class: 'chip-x', 'aria-hidden': 'true' }, '×') : null,
        );
      }),
    );
  }

  function focusChip(name) {
    for (const node of chipsBox.querySelectorAll('.chip')) {
      if (node.dataset.label === name) {
        node.focus();
        return;
      }
    }
  }

  function toggleLabel(name, { focus = false } = {}) {
    if (activeLabels.includes(name)) activeLabels = activeLabels.filter((n) => n !== name);
    else activeLabels = [...activeLabels, name];
    renderLabelChips();
    if (focus) focusChip(name);
  }

  function commitLabelInput() {
    const raw = labelInput.value;
    if (!raw.trim()) {
      labelInput.value = '';
      return true;
    }
    const tokens = raw.split(/[,，]+/);
    const added = [];
    for (const token of tokens) {
      if (!token.trim()) continue;
      const result = normalizeLabelToken(token);
      if (result.error) {
        showError(result.error);
        labelInput.focus();
        return false;
      }
      if (!activeLabels.includes(result.name)) activeLabels.push(result.name);
      added.push(result.name);
    }
    labelInput.value = '';
    renderLabelChips();
    if (added.length) clearError();
    return true;
  }

  function updateNotesVisibility() {
    const preview = notesMode === 'preview';
    previewPane.hidden = !preview;
    editPane.hidden = preview;
    tabPreview.classList.toggle('active', preview);
    tabEdit.classList.toggle('active', !preview);
    tabPreview.setAttribute('aria-selected', String(preview));
    tabEdit.setAttribute('aria-selected', String(!preview));
  }

  function refreshPreview() {
    if (!notesValue.trim()) {
      previewPane.replaceChildren(h('p', { class: 'notes-empty' }, '暂无备注。切换到“编辑”写点什么。'));
      return;
    }
    previewPane.innerHTML = renderMarkdown(notesValue);
  }

  function setNotesMode(next) {
    notesMode = next === 'edit' ? 'edit' : 'preview';
    if (notesMode === 'edit') {
      editPane.value = notesValue;
    } else {
      refreshPreview();
    }
    updateNotesVisibility();
  }

  function resetDeleteConfirm() {
    if (deleteTimer) {
      clearTimeout(deleteTimer);
      deleteTimer = null;
    }
    deleteArmed = false;
    deleteBtn.textContent = '删除';
    deleteBtn.classList.remove('confirming');
  }

  function setBusy(next, label = '') {
    busy = next;
    dialog.classList.toggle('is-busy', next);
    saveBtn.disabled = next;
    cancelBtn.disabled = next;
    archiveBtn.disabled = next;
    deleteBtn.disabled = next;
    const closeBtn = dialog.querySelector('.dialog-close');
    if (closeBtn) closeBtn.disabled = next;
    const normalSave = isEdit ? '保存' : '创建';
    saveBtn.textContent = next && label && label.includes('保存') ? label : next && label && label.includes('创建') ? label : normalSave;
    if (next && label === '归档中…') archiveBtn.textContent = label;
    else archiveBtn.textContent = '归档';
  }

  // ----- Actions --------------------------------------------------------
  function close() {
    if (closed) return;
    closed = true;
    resetDeleteConfirm();
    if (copyResetTimer) {
      clearTimeout(copyResetTimer);
      copyResetTimer = null;
    }
    document.removeEventListener('keydown', onDocumentKeydown, true);
    overlay.remove();
    document.body.classList.remove('modal-open');
    let focusTarget = previousFocus && previousFocus.isConnected ? previousFocus : null;
    if (!focusTarget && lastSavedId) {
      focusTarget = document.querySelector(
        `.card[data-task-id="${lastSavedId}"] .card-check, .card[data-task-id="${lastSavedId}"]`,
      );
    }
    if (focusTarget && typeof focusTarget.focus === 'function') {
      try {
        focusTarget.focus({ preventScroll: true });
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

  async function save() {
    if (busy) return;
    clearError();
    if (!commitLabelInput()) return;
    const title = titleInput.value.trim();
    if (!title) {
      showError('标题不能为空');
      titleInput.focus();
      return;
    }
    const dateValue = dateInput.value.trim() || null;
    const timeRaw = timeInput.value.trim();
    const timeValue = timeRaw ? timeRaw.slice(0, 5) : null;
    const payload = {
      title,
      notes: notesValue,
      date: dateValue,
      time: timeValue,
      priority,
      labels: [...activeLabels],
    };
    if (isEdit && done !== Boolean(task.done)) payload.done = done;

    setBusy(true, isEdit ? '保存中…' : '创建中…');
    try {
      const saved = isEdit ? await api.patchTask(task.id, payload) : await api.createTask(payload);
      lastSavedId = saved.id;
      if (typeof options.onSaved === 'function') await options.onSaved(saved, { mode: isEdit ? 'edit' : 'create' });
      setBusy(false);
      close();
    } catch (err) {
      setBusy(false);
      showError(err && err.message ? err.message : '保存失败');
    }
  }

  async function archive() {
    if (busy || !isEdit) return;
    clearError();
    setBusy(true, '归档中…');
    try {
      const saved = await api.patchTask(task.id, { archived: true });
      if (typeof options.onArchived === 'function') await options.onArchived(saved);
      setBusy(false);
      close();
    } catch (err) {
      setBusy(false);
      showError(err && err.message ? err.message : '归档失败');
    }
  }

  async function remove() {
    if (busy || !isEdit) return;
    if (!deleteArmed) {
      deleteArmed = true;
      deleteBtn.textContent = '再点一次确认删除';
      deleteBtn.classList.add('confirming');
      deleteTimer = setTimeout(resetDeleteConfirm, 4000);
      return;
    }
    resetDeleteConfirm();
    clearError();
    setBusy(true, '删除中…');
    try {
      await api.deleteTask(task.id);
      if (typeof options.onDeleted === 'function') await options.onDeleted(task);
      setBusy(false);
      close();
    } catch (err) {
      setBusy(false);
      showError(err && err.message ? err.message : '删除失败');
    }
  }

  async function copyTaskId() {
    if (!isEdit) return;
    const ok = await copyTextToClipboard(task.id);
    if (copyResetTimer) {
      clearTimeout(copyResetTimer);
      copyResetTimer = null;
    }
    metaText.classList.toggle('is-copied', ok);
    metaText.classList.toggle('is-copy-failed', !ok);
    metaText.textContent = ok ? '已复制任务 ID' : '复制失败';
    if (ok) {
      toast('已复制任务 ID', 'success');
    } else {
      toast('复制失败，请手动复制任务 ID', 'error');
    }
    copyResetTimer = setTimeout(() => {
      metaText.textContent = task.id;
      metaText.classList.remove('is-copied', 'is-copy-failed');
      copyResetTimer = null;
    }, 1600);
  }

  // ----- Events ---------------------------------------------------------
  function onDocumentKeydown(event) {
    if (event.key === 'Tab') {
      const focusables = [
        ...dialog.querySelectorAll(
          'button:not([disabled]), input:not([disabled]), textarea:not([disabled]), select:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])',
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
      if (!busy) close();
      return;
    }
    if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
      event.preventDefault();
      event.stopPropagation();
      save();
    }
  }

  form.addEventListener('submit', (event) => {
    event.preventDefault();
    save();
  });

  dateInput.addEventListener('input', updateDateHint);
  dateInput.addEventListener('change', updateDateHint);
  dateClear.addEventListener('click', () => {
    dateInput.value = '';
    updateDateHint();
    dateInput.focus();
  });
  timeClear.addEventListener('click', () => {
    timeInput.value = '';
    timeInput.focus();
  });

  priorityGroup.addEventListener('click', (event) => {
    const btn = event.target.closest('[data-priority]');
    if (!btn) return;
    priority = Number(btn.dataset.priority) || 0;
    renderPriority();
  });
  priorityGroup.addEventListener('keydown', (event) => {
    const keys = ['ArrowRight', 'ArrowDown', 'ArrowLeft', 'ArrowUp'];
    if (!keys.includes(event.key)) return;
    event.preventDefault();
    const delta = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1 : -1;
    priority = (priority + delta + PRIORITIES.length) % PRIORITIES.length;
    renderPriority();
    const activeBtn = priorityButtons.find((b) => Number(b.dataset.priority) === priority);
    if (activeBtn) activeBtn.focus();
  });

  doneInput.addEventListener('change', () => {
    done = doneInput.checked;
  });

  chipsBox.addEventListener('click', (event) => {
    const chip = event.target.closest('.chip');
    if (!chip) return;
    toggleLabel(chip.dataset.label, { focus: true });
  });
  labelInput.addEventListener('input', () => {
    if (/[,，]/.test(labelInput.value)) commitLabelInput();
  });
  labelInput.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      clearError();
      commitLabelInput();
    } else if (event.key === 'Backspace' && labelInput.value === '' && activeLabels.length > 0) {
      const removed = activeLabels[activeLabels.length - 1];
      activeLabels = activeLabels.slice(0, -1);
      renderLabelChips();
      void removed;
    }
  });

  tabPreview.addEventListener('click', () => setNotesMode('preview'));
  tabEdit.addEventListener('click', () => {
    setNotesMode('edit');
    editPane.focus();
  });
  editPane.addEventListener('input', () => {
    notesValue = editPane.value;
  });

  metaText.addEventListener('click', copyTaskId);
  archiveBtn.addEventListener('click', archive);
  deleteBtn.addEventListener('click', remove);
  cancelBtn.addEventListener('click', () => {
    if (!busy) close();
  });
  saveBtn.addEventListener('click', save);
  dialog.querySelector('.dialog-close').addEventListener('click', () => {
    if (!busy) close();
  });
  overlay.addEventListener('mousedown', (event) => {
    if (event.target === overlay && !busy) close();
  });

  // ----- Mount ----------------------------------------------------------
  document.body.appendChild(overlay);
  document.body.classList.add('modal-open');
  document.addEventListener('keydown', onDocumentKeydown, true);

  renderPriority();
  updateDateHint();
  renderLabelChips();
  refreshPreview();
  updateNotesVisibility();

  titleInput.focus();
  if (isEdit) {
    try {
      titleInput.setSelectionRange(titleInput.value.length, titleInput.value.length);
    } catch {
      /* ignore */
    }
  }

  return { close, element: overlay };
}
