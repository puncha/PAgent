// Label management modal: create, rename (with merge confirmation), recolor
// and two-step delete. All API calls go through `options.actions` callbacks
// supplied by the board so it can apply optimistic state and roll back.
import { h } from './dom.js';
import { toast } from './toast.js';
import {
  NEUTRAL_LABEL_COLOR,
  normalizeLabelToken,
  recolorLabelInfo,
  removeLabelFromList,
  renameLabelInfoList,
  replaceLabelInfo,
  sortLabelInfos,
} from './labels.js';

function messageOf(err) {
  return err && err.message ? err.message : '未知错误';
}

function swatchValue(color) {
  return /^#[0-9a-f]{6}$/i.test(String(color || '')) ? String(color) : NEUTRAL_LABEL_COLOR;
}

function normalizeInfos(list) {
  return sortLabelInfos(
    (Array.isArray(list) ? list : []).map((label) => {
      const count = Number(label.task_count);
      return {
        name: String(label.name),
        color: String(label.color || NEUTRAL_LABEL_COLOR),
        task_count: Number.isFinite(count) && count > 0 ? count : 0,
      };
    }),
  );
}

export function openLabelDialog(options = {}) {
  const actions = options.actions || {};
  const previousFocus = document.activeElement;

  let labels = normalizeInfos(options.labels);
  let busy = false;
  let closed = false;
  let error = '';
  let editing = null; // { name, draft, mergeTarget }
  let armedDelete = null;
  let armTimer = null;

  // ----- DOM -----------------------------------------------------------
  const newInput = h('input', {
    type: 'text',
    class: 'label-new-input',
    placeholder: '输入新标签名，回车创建，如 work',
    maxlength: '80',
    autocomplete: 'off',
    'aria-label': '新标签名',
  });
  const addBtn = h(
    'button',
    { type: 'submit', class: 'btn btn-primary btn-small label-add-btn', dataset: { act: 'create-label' } },
    '添加',
  );
  const createForm = h('form', { class: 'label-create', novalidate: true }, newInput, addBtn);

  const errorBox = h('p', { class: 'form-error label-dialog-error', role: 'alert', hidden: true });
  const listEl = h('div', { class: 'label-list', role: 'list', 'aria-label': '全部标签' });

  const hint = h(
    'p',
    { class: 'label-dialog-hint' },
    '删除标签会改写所有引用它的任务文件（包括已归档任务），并从 .pagent/labels.yaml 中移除。此操作不可撤销。',
  );
  const closeFootBtn = h('button', { type: 'button', class: 'btn', dataset: { act: 'close' } }, '关闭');
  const closeHeadBtn = h(
    'button',
    { type: 'button', class: 'icon-btn dialog-close', dataset: { act: 'close' }, 'aria-label': '关闭', title: '关闭（Esc）' },
    '×',
  );

  const dialog = h(
    'div',
    { class: 'dialog label-dialog', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'label-dialog-title' },
    h(
      'header',
      { class: 'dialog-head' },
      h(
        'div',
        {},
        h('div', { class: 'eyebrow' }, 'PAgent · 标签'),
        h('h2', { id: 'label-dialog-title', class: 'dialog-title' }, '标签管理'),
      ),
      closeHeadBtn,
    ),
    h('div', { class: 'dialog-body label-dialog-body' }, createForm, errorBox, listEl),
    h('footer', { class: 'dialog-foot label-dialog-foot' }, hint, h('div', { class: 'foot-right' }, closeFootBtn)),
  );
  const overlay = h('div', { class: 'modal-overlay', dataset: { modal: 'label' } }, dialog);

  // ----- Helpers -------------------------------------------------------
  function setError(message) {
    error = message || '';
    errorBox.textContent = error;
    errorBox.hidden = !error;
  }

  function focusEl(el, { select = false } = {}) {
    if (!el || typeof el.focus !== 'function') return;
    try {
      el.focus({ preventScroll: true });
    } catch {
      /* ignore */
    }
    if (select && typeof el.select === 'function') {
      try {
        el.select();
      } catch {
        /* ignore */
      }
    }
  }

  function resetArm() {
    if (armTimer) {
      clearTimeout(armTimer);
      armTimer = null;
    }
    armedDelete = null;
  }

  function findRowButton(name, act) {
    for (const row of listEl.querySelectorAll('[data-label-row]')) {
      if (row.dataset.labelRow === name) return row.querySelector(`button[data-act="${act}"]`);
    }
    return null;
  }

  function focusRenameInput() {
    focusEl(listEl.querySelector('.label-rename-input'), { select: true });
  }

  function renderList() {
    if (labels.length === 0) {
      listEl.replaceChildren(
        h('p', { class: 'label-empty' }, '还没有标签。先在任务里添加标签，或在这里新建一个。'),
      );
      return;
    }
    listEl.replaceChildren(...labels.map(renderRow));
  }

  function renderRow(label) {
    const isEditing = Boolean(editing && editing.name === label.name);
    const isArmed = armedDelete === label.name;
    const pending = Boolean(label.pending);
    const count = Number(label.task_count) || 0;
    const countText = pending ? '创建中…' : count > 0 ? `${count} 个任务` : '未使用';

    const colorInput = h('input', {
      type: 'color',
      class: 'label-color-input',
      value: swatchValue(label.color),
      dataset: { color: label.name },
      disabled: busy || pending,
      'aria-label': `修改 #${label.name} 的颜色`,
      title: `修改 #${label.name} 的颜色`,
    });

    let titleNode;
    if (isEditing) {
      titleNode = h('input', {
        type: 'text',
        class: 'label-rename-input',
        value: editing.draft,
        maxlength: '80',
        autocomplete: 'off',
        disabled: busy || Boolean(editing.mergeTarget),
        'aria-label': `重命名标签 #${label.name}`,
      });
    } else {
      titleNode = h(
        'div',
        { class: 'label-row-title' },
        h('span', { class: 'label-row-hash', 'aria-hidden': 'true' }, '#'),
        h('span', { class: 'label-row-name' }, label.name),
      );
    }

    const actionsNode = h('div', { class: 'label-row-actions' });
    if (pending) {
      // Placeholder row while POST is in flight; no actions yet.
    } else if (isEditing) {
      if (editing.mergeTarget) {
        actionsNode.append(
          h(
            'button',
            {
              type: 'button',
              class: 'btn btn-small btn-primary',
              dataset: { act: 'confirm-merge' },
              disabled: busy,
            },
            '确认合并',
          ),
          h(
            'button',
            { type: 'button', class: 'btn btn-small btn-ghost', dataset: { act: 'cancel-merge' }, disabled: busy },
            '取消',
          ),
        );
      } else {
        actionsNode.append(
          h(
            'button',
            { type: 'button', class: 'btn btn-small btn-primary', dataset: { act: 'save-rename' }, disabled: busy },
            '保存',
          ),
          h(
            'button',
            { type: 'button', class: 'btn btn-small btn-ghost', dataset: { act: 'cancel-rename' }, disabled: busy },
            '取消',
          ),
        );
      }
    } else {
      actionsNode.append(
        h(
          'button',
          { type: 'button', class: 'btn btn-small', dataset: { act: 'rename' }, disabled: busy },
          '重命名',
        ),
        h(
          'button',
          {
            type: 'button',
            class: `btn btn-small btn-danger${isArmed ? ' confirming' : ''}`,
            dataset: { act: 'delete' },
            disabled: busy,
          },
          isArmed ? '确认删除？' : '删除',
        ),
      );
    }

    const main = h(
      'div',
      { class: 'label-row-main' },
      colorInput,
      h(
        'div',
        { class: 'label-row-names' },
        titleNode,
        h('span', { class: 'label-row-count' }, countText),
      ),
      actionsNode,
    );

    const parts = [main];
    if (isEditing && editing.mergeTarget) {
      parts.push(
        h(
          'p',
          { class: 'label-row-warning label-merge-warning', role: 'status' },
          `标签 #${editing.mergeTarget} 已存在，继续会把 #${label.name} 合并到 #${editing.mergeTarget}（任务改挂 #${editing.mergeTarget}，颜色以 #${editing.mergeTarget} 为准）。`,
        ),
      );
    }
    if (isArmed) {
      const warning =
        count > 0
          ? `将从 ${count} 个任务中移除 #${label.name}，并从 labels.yaml 删除该标签。此操作不可撤销。`
          : `没有任务使用 #${label.name}，将从 labels.yaml 删除该标签。此操作不可撤销。`;
      parts.push(h('p', { class: 'label-row-warning label-delete-warning', role: 'status' }, warning));
    }

    const classes = ['label-row'];
    if (isEditing) classes.push('is-editing');
    if (isArmed) classes.push('is-armed');
    if (pending) classes.push('is-pending');
    return h(
      'div',
      { class: classes.join(' '), role: 'listitem', dataset: { labelRow: label.name } },
      ...parts,
    );
  }

  function setBusy(next) {
    busy = next;
    dialog.classList.toggle('is-busy', busy);
    newInput.disabled = busy;
    addBtn.disabled = busy;
    closeFootBtn.disabled = busy;
    closeHeadBtn.disabled = busy;
    listEl.setAttribute('aria-busy', String(busy));
    renderList();
  }

  // ----- Edit state ----------------------------------------------------
  function cancelEditing({ focusButton = true } = {}) {
    const oldName = editing ? editing.name : null;
    editing = null;
    renderList();
    if (focusButton && oldName) {
      const button = findRowButton(oldName, 'rename');
      if (button) focusEl(button);
      else focusEl(newInput);
    }
  }

  function startEditing(name) {
    if (busy) return;
    resetArm();
    setError('');
    editing = { name, draft: name, mergeTarget: null };
    renderList();
    focusRenameInput();
  }

  function submitRenameEdit() {
    if (busy || !editing) return;
    if (editing.mergeTarget) {
      performRename();
      return;
    }
    const oldName = editing.name;
    const result = normalizeLabelToken(editing.draft);
    if (result.error) {
      setError(result.error);
      focusRenameInput();
      return;
    }
    const newName = result.name;
    if (newName === oldName) {
      setError('');
      cancelEditing();
      return;
    }
    if (labels.some((label) => label.name === newName)) {
      setError('');
      editing.draft = newName;
      editing.mergeTarget = newName;
      renderList();
      focusEl(listEl.querySelector('[data-act="confirm-merge"]'));
      return;
    }
    editing.draft = newName;
    performRename();
  }

  async function performRename() {
    if (busy || !editing) return;
    const oldName = editing.name;
    const target = editing.mergeTarget || normalizeLabelToken(editing.draft).name;
    if (!target || target === oldName) {
      cancelEditing();
      return;
    }
    setError('');
    setBusy(true);
    try {
      const info = await actions.rename(oldName, target);
      labels = replaceLabelInfo(removeLabelFromList(labels, oldName), info);
      editing = null;
      setBusy(false);
      toast(`已重命名标签 #${oldName} → #${info.name}`, 'success');
      const renameBtn = findRowButton(info.name, 'rename');
      focusEl(renameBtn || newInput);
    } catch (err) {
      setBusy(false);
      setError(`重命名失败：${messageOf(err)}`);
      if (editing && editing.mergeTarget) focusEl(listEl.querySelector('[data-act="confirm-merge"]'));
      else focusRenameInput();
    }
  }

  // ----- Actions -------------------------------------------------------
  async function createLabel(event) {
    event.preventDefault();
    if (busy) return;
    const raw = newInput.value;
    if (!raw.trim()) {
      setError('标签名不能为空');
      focusEl(newInput);
      return;
    }
    const result = normalizeLabelToken(raw);
    if (result.error) {
      setError(result.error);
      focusEl(newInput);
      return;
    }
    const name = result.name;
    setError('');
    const before = labels;
    const existed = labels.some((label) => label.name === name);
    if (!existed) {
      labels = sortLabelInfos([
        ...labels,
        { name, color: NEUTRAL_LABEL_COLOR, task_count: 0, pending: true },
      ]);
    }
    setBusy(true);
    try {
      const info = await actions.create(name);
      labels = replaceLabelInfo(before, info);
      newInput.value = '';
      setBusy(false);
      toast(`已创建标签 #${info.name}`, 'success');
      focusEl(newInput);
    } catch (err) {
      labels = before;
      setBusy(false);
      setError(`创建失败：${messageOf(err)}`);
      focusEl(newInput);
    }
  }

  async function recolorLabel(name, color) {
    if (busy) return;
    const current = labels.find((label) => label.name === name);
    if (!current) return;
    const nextColor = String(color || '').toLowerCase();
    if (!/^#[0-9a-f]{6}$/.test(nextColor) || nextColor === String(current.color).toLowerCase()) return;
    setError('');
    const before = labels;
    labels = recolorLabelInfo(labels, name, nextColor);
    setBusy(true);
    try {
      const info = await actions.recolor(name, nextColor);
      labels = replaceLabelInfo(labels, info);
      setBusy(false);
      toast(`已修改 #${info.name} 的颜色`, 'success');
    } catch (err) {
      labels = before;
      setBusy(false);
      setError(`修改颜色失败：${messageOf(err)}`);
    }
  }

  async function performDelete(name) {
    if (busy) return;
    const row = labels.find((label) => label.name === name);
    if (!row) return;
    const count = Number(row.task_count) || 0;
    const before = labels;
    setError('');
    labels = removeLabelFromList(labels, name);
    setBusy(true);
    try {
      await actions.remove(name);
      setBusy(false);
      const message =
        count > 0
          ? `已删除标签 #${name}，已从 ${count} 个任务中移除`
          : `已删除标签 #${name}（未被任务使用）`;
      toast(message, 'success');
      focusEl(newInput);
    } catch (err) {
      labels = before;
      const message = messageOf(err);
      if (err && err.status === 404 && typeof actions.reloadLabels === 'function') {
        try {
          labels = normalizeInfos(await actions.reloadLabels());
        } catch {
          /* keep the restored list; board refresh will reconcile */
        }
      }
      setBusy(false);
      setError(`删除失败：${message}`);
      toast(`删除失败：${message}`, 'error');
      focusEl(newInput);
    }
  }

  function onDeleteClick(name) {
    if (busy) return;
    if (armedDelete !== name) {
      resetArm();
      editing = null;
      armedDelete = name;
      setError('');
      renderList();
      const button = findRowButton(name, 'delete');
      focusEl(button);
      armTimer = setTimeout(() => {
        armTimer = null;
        armedDelete = null;
        renderList();
      }, 4000);
      return;
    }
    resetArm();
    performDelete(name);
  }

  // ----- Events --------------------------------------------------------
  createForm.addEventListener('submit', createLabel);

  listEl.addEventListener('click', (event) => {
    const btn = event.target instanceof Element ? event.target.closest('button[data-act]') : null;
    if (!btn || btn.disabled) return;
    const row = btn.closest('[data-label-row]');
    if (!row) return;
    const name = row.dataset.labelRow;
    switch (btn.dataset.act) {
      case 'rename':
        startEditing(name);
        break;
      case 'cancel-rename':
        if (!busy) cancelEditing();
        break;
      case 'cancel-merge':
        if (!busy && editing) {
          editing.mergeTarget = null;
          renderList();
          focusRenameInput();
        }
        break;
      case 'save-rename':
        submitRenameEdit();
        break;
      case 'confirm-merge':
        performRename();
        break;
      case 'delete':
        onDeleteClick(name);
        break;
      default:
        break;
    }
  });

  listEl.addEventListener('input', (event) => {
    const input = event.target instanceof Element ? event.target.closest('.label-rename-input') : null;
    if (input && editing) editing.draft = input.value;
  });

  listEl.addEventListener('change', (event) => {
    const input = event.target instanceof Element ? event.target.closest('input[data-color]') : null;
    if (input) recolorLabel(input.dataset.color, input.value);
  });

  listEl.addEventListener('keydown', (event) => {
    const input = event.target instanceof Element ? event.target.closest('.label-rename-input') : null;
    if (!input || busy) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      event.stopPropagation();
      submitRenameEdit();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      if (editing && editing.mergeTarget) {
        editing.mergeTarget = null;
        renderList();
        focusRenameInput();
      } else {
        cancelEditing();
      }
    }
  });

  for (const btn of [closeHeadBtn, closeFootBtn]) {
    btn.addEventListener('click', () => {
      if (!busy) close();
    });
  }

  overlay.addEventListener('mousedown', (event) => {
    if (event.target === overlay && !busy) close();
  });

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
      if (busy) return;
      if (editing) {
        if (editing.mergeTarget) {
          editing.mergeTarget = null;
          renderList();
          focusRenameInput();
        } else {
          cancelEditing();
        }
        return;
      }
      if (armedDelete) {
        resetArm();
        renderList();
        focusEl(newInput);
        return;
      }
      close();
    }
  }

  function close() {
    if (closed || busy) return;
    closed = true;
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

  // ----- Mount ---------------------------------------------------------
  document.body.appendChild(overlay);
  document.body.classList.add('modal-open');
  document.addEventListener('keydown', onDocumentKeydown, true);
  renderList();
  focusEl(newInput);

  return { close, element: overlay };
}
