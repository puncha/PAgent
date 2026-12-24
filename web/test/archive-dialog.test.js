import { afterEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  archive: vi.fn(),
  trash: vi.fn(),
  restoreTrash: vi.fn(),
  purgeTrash: vi.fn(),
  patchTask: vi.fn(),
  deleteTask: vi.fn(),
}));

vi.mock('../src/api.js', () => ({ api: mocks }));

import { openArchiveDialog } from '../src/archive-dialog.js';

async function flush() {
  await Promise.resolve();
  await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

function toastTexts() {
  return [...document.querySelectorAll('.toast-msg')].map((node) => node.textContent);
}

function trashTab() {
  return document.querySelector('.archive-tab[data-tab="trash"]');
}

function archiveTab() {
  return document.querySelector('.archive-tab[data-tab="archive"]');
}

function trashItem(name) {
  return document.querySelector(`.archive-item[data-name="${name}"]`);
}

function purgeButton() {
  return document.querySelector('.archive-purge-btn');
}

function closeDialog() {
  document.querySelector('.dialog-close')?.click();
}

const archiveTask = {
  id: '01J00000000000000000000001',
  title: '归档任务',
  notes: '旧备注',
  date: '2026-01-05',
  time: null,
  done: false,
  priority: 1,
  labels: ['work'],
  updated_at: '2026-01-06T10:00:00+08:00',
};

const trashEntries = () => [
  {
    name: '01J00000000000000000000002.md',
    trash_path: '.pagent/trash/01J00000000000000000000002.md',
    id: '01J00000000000000000000002',
    title: '回收任务',
    notes: '回收备注',
    date: '2026-01-07',
    time: '09:30',
    done: false,
    priority: 0,
    labels: ['home'],
    archived: false,
    updated_at: '2026-01-08T10:00:00+08:00',
    size: 100,
    valid: true,
  },
  {
    name: '01J00000000000000000000003.md',
    trash_path: '.pagent/trash/01J00000000000000000000003.md',
    id: '01J00000000000000000000003',
    title: '已归档回收任务',
    notes: '',
    date: '2026-01-09',
    time: null,
    done: true,
    priority: 0,
    labels: [],
    archived: true,
    updated_at: null,
    size: 80,
    valid: true,
  },
  {
    name: 'plain.md',
    trash_path: '.pagent/trash/plain.md',
    id: null,
    title: null,
    notes: null,
    date: null,
    time: null,
    done: null,
    priority: null,
    labels: [],
    archived: null,
    updated_at: null,
    size: 12,
    valid: false,
    error: '不是任务文件',
  },
];

afterEach(() => {
  document.querySelectorAll('.modal-overlay, #toasts').forEach((node) => node.remove());
  document.body.className = '';
  vi.clearAllMocks();
});

describe('openArchiveDialog', () => {
  it('searches archived tasks and restores or deletes with callbacks', async () => {
    mocks.archive.mockResolvedValue({ tasks: [archiveTask] });
    mocks.trash.mockResolvedValue({ entries: [] });
    mocks.patchTask.mockResolvedValue({ ...archiveTask, archived: false });
    mocks.deleteTask.mockResolvedValue(null);
    const onRestored = vi.fn().mockResolvedValue(undefined);
    const onDeleted = vi.fn().mockResolvedValue(undefined);
    openArchiveDialog({ onRestored, onDeleted, colorOf: () => '#d9482b' });
    await flush();

    expect(mocks.archive).toHaveBeenCalledWith('');
    expect(document.querySelector('.archive-list').textContent).toContain('归档任务');
    const input = document.querySelector('.archive-search-input');
    input.value = '旧备';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await new Promise((resolve) => setTimeout(resolve, 230));
    await flush();
    expect(mocks.archive).toHaveBeenLastCalledWith('旧备');

    document.querySelector('[data-action="restore"]').click();
    await flush();
    expect(mocks.patchTask).toHaveBeenCalledWith(archiveTask.id, { archived: false });
    expect(onRestored).toHaveBeenCalledWith({ ...archiveTask, archived: false });
    expect(document.querySelector('.archive-list').textContent).toContain(
      '没有找到匹配的归档任务',
    );

    closeDialog();
  });

  it('switches to the trash tab, filters locally, and restores entries', async () => {
    mocks.archive.mockResolvedValue({ tasks: [archiveTask] });
    mocks.trash.mockResolvedValue({ entries: trashEntries() });
    mocks.restoreTrash.mockResolvedValue({
      id: '01J00000000000000000000002',
      title: '回收任务',
      archived: false,
      date: '2026-01-07',
    });
    const onTrashRestored = vi.fn().mockResolvedValue(undefined);
    openArchiveDialog({ onTrashRestored, colorOf: () => '#3f9fb5' });
    await flush();

    expect(purgeButton().closest('.archive-trash-bar').hidden).toBe(true);
    trashTab().click();
    await flush();
    expect(mocks.trash).toHaveBeenCalledTimes(1);
    expect(trashTab().getAttribute('aria-selected')).toBe('true');
    expect(archiveTab().getAttribute('aria-selected')).toBe('false');
    expect(purgeButton().closest('.archive-trash-bar').hidden).toBe(false);
    expect(trashItem('01J00000000000000000000002.md').textContent).toContain('回收备注');
    expect(trashItem('01J00000000000000000000003.md').textContent).toContain('已归档');
    expect(trashItem('plain.md').textContent).toContain('无法恢复：不是任务文件');
    expect(trashItem('plain.md').querySelector('[data-action="restore"]').disabled).toBe(true);

    const input = document.querySelector('.archive-search-input');
    input.value = '回收备注';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    expect(document.querySelectorAll('.archive-item')).toHaveLength(1);
    expect(trashItem('01J00000000000000000000002.md')).not.toBeNull();
    expect(input.placeholder).toContain('回收站');

    trashItem('01J00000000000000000000002.md')
      .querySelector('[data-action="restore"]')
      .click();
    await flush();
    expect(mocks.restoreTrash).toHaveBeenCalledWith('01J00000000000000000000002.md');
    expect(onTrashRestored).toHaveBeenCalledWith({
      id: '01J00000000000000000000002',
      title: '回收任务',
      archived: false,
      date: '2026-01-07',
    });
    expect(trashItem('01J00000000000000000000002.md')).toBeNull();

    input.value = '';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    expect(document.querySelectorAll('.archive-item')).toHaveLength(2);
    closeDialog();
  });

  it('shows restore conflicts inline and as an error toast, keeping the entry', async () => {
    mocks.archive.mockResolvedValue({ tasks: [] });
    mocks.trash.mockResolvedValue({ entries: [trashEntries()[0]] });
    mocks.restoreTrash.mockRejectedValue(new Error('任务 ID 已存在于 vault'));
    const onTrashRestored = vi.fn();
    openArchiveDialog({ onTrashRestored });
    await flush();
    trashTab().click();
    await flush();

    trashItem('01J00000000000000000000002.md')
      .querySelector('[data-action="restore"]')
      .click();
    await flush();
    const status = document.querySelector('.archive-status');
    expect(status.hidden).toBe(false);
    expect(status.textContent).toBe('恢复失败：任务 ID 已存在于 vault');
    expect(toastTexts()).toContain('恢复失败：任务 ID 已存在于 vault');
    expect(onTrashRestored).not.toHaveBeenCalled();
    expect(trashItem('01J00000000000000000000002.md')).not.toBeNull();
    expect(
      trashItem('01J00000000000000000000002.md').querySelector('[data-action="restore"]')
        .disabled,
    ).toBe(false);
    closeDialog();
  });

  it('requires a second click to purge and reports blockers', async () => {
    mocks.archive.mockResolvedValue({ tasks: [] });
    mocks.trash.mockResolvedValue({ entries: trashEntries() });
    mocks.purgeTrash
      .mockRejectedValueOnce(new Error('磁盘忙'))
      .mockResolvedValueOnce(null);
    const onTrashPurged = vi.fn().mockResolvedValue(undefined);
    openArchiveDialog({ onTrashPurged });
    await flush();
    trashTab().click();
    await flush();

    expect(purgeButton().textContent).toBe('清空回收站');
    purgeButton().click();
    expect(purgeButton().textContent).toBe('确认清空？');
    expect(purgeButton().classList.contains('confirming')).toBe(true);
    expect(mocks.purgeTrash).not.toHaveBeenCalled();

    // Switching tabs cancels the armed confirmation.
    archiveTab().click();
    await flush();
    trashTab().click();
    await flush();
    expect(purgeButton().textContent).toBe('清空回收站');

    purgeButton().click();
    purgeButton().click();
    await flush();
    expect(mocks.purgeTrash).toHaveBeenCalledTimes(1);
    expect(document.querySelector('.archive-status').textContent).toBe('清空失败：磁盘忙');
    expect(toastTexts()).toContain('清空失败：磁盘忙');
    expect(document.querySelectorAll('.archive-item')).toHaveLength(3);

    purgeButton().click();
    purgeButton().click();
    await flush();
    expect(mocks.purgeTrash).toHaveBeenCalledTimes(2);
    expect(onTrashPurged).toHaveBeenCalledWith(3);
    expect(document.querySelectorAll('.archive-item')).toHaveLength(0);
    expect(document.querySelector('.archive-list').textContent).toContain('回收站是空的');
    expect(purgeButton().disabled).toBe(true);
    closeDialog();
  });

  it('resets armed delete confirmation when the dialog closes', async () => {
    mocks.archive.mockResolvedValue({ tasks: [archiveTask] });
    mocks.trash.mockResolvedValue({ entries: [] });
    mocks.deleteTask.mockResolvedValue(null);
    openArchiveDialog();
    await flush();
    document.querySelector('[data-action="delete"]').click();
    expect(document.querySelector('[data-action="delete"]').textContent).toBe('确认删除？');
    closeDialog();
    expect(document.querySelector('.archive-dialog')).toBeNull();
    expect(mocks.deleteTask).not.toHaveBeenCalled();
  });
});
