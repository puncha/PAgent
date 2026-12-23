import { afterEach, describe, expect, it, vi } from 'vitest';
import { openLabelDialog } from '../src/label-dialog.js';

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flush() {
  await Promise.resolve();
  await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

function toastTexts() {
  return [...document.querySelectorAll('.toast-msg')].map((node) => node.textContent);
}

function row(name) {
  return document.querySelector(`[data-label-row="${name}"]`);
}

function rowButton(name, act) {
  return row(name)?.querySelector(`button[data-act="${act}"]`);
}

function closeDialog() {
  const button = document.querySelector('.label-dialog-foot [data-act="close"]');
  if (button && !button.disabled) button.click();
}

const baseLabels = () => [
  { name: 'work', color: '#d9482b', task_count: 2 },
  { name: 'spare', color: '#445566', task_count: 0 },
];

afterEach(() => {
  document.querySelectorAll('.modal-overlay, #toasts').forEach((node) => node.remove());
  document.body.className = '';
});

describe('openLabelDialog', () => {
  it('shows labels with counts and creates a label with an optimistic placeholder', async () => {
    const pending = deferred();
    const actions = {
      create: vi.fn(() => pending.promise),
      rename: vi.fn(),
      recolor: vi.fn(),
      remove: vi.fn(),
      reloadLabels: vi.fn(),
    };
    openLabelDialog({ labels: baseLabels(), actions });
    expect(row('work').textContent).toContain('2 个任务');
    expect(row('spare').textContent).toContain('未使用');

    const input = document.querySelector('.label-new-input');
    input.value = '  ##new ';
    document.querySelector('.label-create').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(actions.create).toHaveBeenCalledWith('new');
    expect(row('new').classList.contains('is-pending')).toBe(true);
    expect(row('new').textContent).toContain('创建中…');
    expect(row('new').querySelector('input[type="color"]').value).toBe('#b9a78c');

    pending.resolve({ name: 'new', color: '#123456', task_count: 0 });
    await flush();
    expect(row('new').classList.contains('is-pending')).toBe(false);
    expect(row('new').querySelector('input[type="color"]').value).toBe('#123456');
    expect(toastTexts()).toContain('已创建标签 #new');
    expect(input.value).toBe('');

    closeDialog();
    expect(document.querySelector('.label-dialog')).toBeNull();
  });

  it('shows inline feedback when creating fails and keeps the existing list', async () => {
    const actions = {
      create: vi.fn().mockRejectedValue(new Error('标签已存在：work')),
      rename: vi.fn(),
      recolor: vi.fn(),
      remove: vi.fn(),
      reloadLabels: vi.fn(),
    };
    openLabelDialog({ labels: [{ name: 'work', color: '#d9482b', task_count: 2 }], actions });
    const input = document.querySelector('.label-new-input');
    input.value = 'work';
    document.querySelector('.label-create').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await flush();
    const error = document.querySelector('.label-dialog-error');
    expect(error.hidden).toBe(false);
    expect(error.textContent).toBe('创建失败：标签已存在：work');
    expect(row('work').textContent).toContain('2 个任务');
    closeDialog();
  });

  it('confirms a rename merge inline and does not close the modal on Escape while editing', async () => {
    const actions = {
      create: vi.fn(),
      rename: vi.fn().mockResolvedValue({ name: 'home', color: '#222222', task_count: 3 }),
      recolor: vi.fn(),
      remove: vi.fn(),
      reloadLabels: vi.fn(),
    };
    openLabelDialog({
      labels: [
        { name: 'work', color: '#111111', task_count: 2 },
        { name: 'home', color: '#222222', task_count: 1 },
      ],
      actions,
    });

    rowButton('work', 'rename').click();
    let input = document.querySelector('.label-rename-input');
    expect(input).not.toBeNull();
    input.value = 'home';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    expect(row('work').textContent).toContain('标签 #home 已存在');
    expect(rowButton('work', 'confirm-merge')).not.toBeNull();
    expect(actions.rename).not.toHaveBeenCalled();

    // Escape cancels the inline edit (merge confirmation backs out to editing first)
    // instead of closing the modal.
    input = document.querySelector('.label-rename-input');
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(document.querySelector('.label-dialog')).not.toBeNull();
    expect(document.querySelector('.label-rename-input')).not.toBeNull();
    expect(row('work').textContent).not.toContain('标签 #home 已存在');

    const editingInput = document.querySelector('.label-rename-input');
    editingInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(document.querySelector('.label-dialog')).not.toBeNull();
    expect(document.querySelector('.label-rename-input')).toBeNull();

    rowButton('work', 'rename').click();
    input = document.querySelector('.label-rename-input');
    input.value = 'home';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    rowButton('work', 'confirm-merge').click();
    await flush();

    expect(actions.rename).toHaveBeenCalledWith('work', 'home');
    expect(row('work')).toBeNull();
    expect(row('home').textContent).toContain('3 个任务');
    expect(toastTexts()).toContain('已重命名标签 #work → #home');
    closeDialog();
  });

  it('ignores a rename to the same normalized name and shows validation errors inline', async () => {
    const actions = {
      create: vi.fn(),
      rename: vi.fn(),
      recolor: vi.fn(),
      remove: vi.fn(),
      reloadLabels: vi.fn(),
    };
    openLabelDialog({ labels: [{ name: 'work', color: '#d9482b', task_count: 2 }], actions });
    rowButton('work', 'rename').click();
    const input = document.querySelector('.label-rename-input');
    input.value = ' #work ';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    expect(actions.rename).not.toHaveBeenCalled();
    expect(document.querySelector('.label-rename-input')).toBeNull();

    rowButton('work', 'rename').click();
    const invalid = document.querySelector('.label-rename-input');
    invalid.value = 'bad name';
    invalid.dispatchEvent(new Event('input', { bubbles: true }));
    invalid.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    expect(actions.rename).not.toHaveBeenCalled();
    expect(document.querySelector('.label-dialog-error').textContent).toBe('标签名不能包含空白：bad name');
    closeDialog();
  });

  it('deletes in two steps, shows the warning, and reports success', async () => {
    const actions = {
      create: vi.fn(),
      rename: vi.fn(),
      recolor: vi.fn(),
      remove: vi.fn().mockResolvedValue(undefined),
      reloadLabels: vi.fn(),
    };
    openLabelDialog({
      labels: [
        ...baseLabels(),
        { name: 'done', color: '#333333', task_count: 1 },
      ],
      actions,
    });
    rowButton('work', 'delete').click();
    expect(rowButton('work', 'delete').textContent).toBe('确认删除？');
    expect(row('work').textContent).toContain('将从 2 个任务中移除 #work');
    expect(actions.remove).not.toHaveBeenCalled();

    rowButton('done', 'delete').click();
    expect(rowButton('work', 'delete').textContent).toBe('删除');
    expect(row('done').textContent).toContain('将从 1 个任务中移除 #done');

    rowButton('done', 'delete').click();
    await flush();
    expect(actions.remove).toHaveBeenCalledWith('done');
    expect(row('done')).toBeNull();
    expect(toastTexts()).toContain('已删除标签 #done，已从 1 个任务中移除');

    rowButton('spare', 'delete').click();
    expect(row('spare').textContent).toContain('没有任务使用 #spare');
    rowButton('spare', 'delete').click();
    await flush();
    expect(toastTexts()).toContain('已删除标签 #spare（未被任务使用）');
    closeDialog();
  });

  it('restores a failed delete, shows inline and toast errors, and reloads on 404', async () => {
    const actions = {
      create: vi.fn(),
      rename: vi.fn(),
      recolor: vi.fn(),
      remove: vi.fn().mockRejectedValue(Object.assign(new Error('找不到标签：work'), { status: 404 })),
      reloadLabels: vi.fn().mockResolvedValue([{ name: 'spare', color: '#445566', task_count: 0 }]),
    };
    openLabelDialog({ labels: baseLabels(), actions });
    rowButton('work', 'delete').click();
    rowButton('work', 'delete').click();
    await flush();
    expect(actions.reloadLabels).toHaveBeenCalledTimes(1);
    expect(row('work')).toBeNull();
    expect(row('spare')).not.toBeNull();
    expect(document.querySelector('.label-dialog-error').textContent).toBe('删除失败：找不到标签：work');
    expect(toastTexts()).toContain('删除失败：找不到标签：work');
    closeDialog();
  });

  it('recolors on change and rolls back the local color on failure', async () => {
    const actions = {
      create: vi.fn(),
      rename: vi.fn(),
      recolor: vi
        .fn()
        .mockResolvedValueOnce({ name: 'work', color: '#aabbcc', task_count: 2 })
        .mockRejectedValueOnce(new Error('颜色无效')),
      remove: vi.fn(),
      reloadLabels: vi.fn(),
    };
    openLabelDialog({ labels: baseLabels(), actions });
    let colorInput = row('work').querySelector('input[type="color"]');
    colorInput.value = '#aabbcc';
    colorInput.dispatchEvent(new Event('change', { bubbles: true }));
    await flush();
    expect(actions.recolor).toHaveBeenCalledWith('work', '#aabbcc');
    expect(row('work').querySelector('input[type="color"]').value).toBe('#aabbcc');
    expect(toastTexts()).toContain('已修改 #work 的颜色');

    colorInput = row('work').querySelector('input[type="color"]');
    colorInput.value = '#000001';
    colorInput.dispatchEvent(new Event('change', { bubbles: true }));
    await flush();
    expect(row('work').querySelector('input[type="color"]').value).toBe('#aabbcc');
    expect(document.querySelector('.label-dialog-error').textContent).toBe('修改颜色失败：颜色无效');
    closeDialog();
  });
});
