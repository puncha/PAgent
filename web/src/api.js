// Thin fetch wrapper around the PAgent HTTP API. All errors surface as
// ApiError with the server's human-readable message.

export class ApiError extends Error {
  constructor(message, status = 0) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

function buildQuery(params) {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params || {})) {
    if (value === undefined || value === null || value === '') continue;
    search.set(key, String(value));
  }
  const text = search.toString();
  return text ? `?${text}` : '';
}

const REQUEST_TIMEOUT_MS = 30000;

async function request(method, path, body) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), REQUEST_TIMEOUT_MS);
  const init = {
    method,
    headers: { Accept: 'application/json' },
    signal: controller.signal,
  };
  if (body !== undefined) {
    init.headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  try {
    let response;
    try {
      response = await fetch(path, init);
    } catch (err) {
      if (err && err.name === 'AbortError') {
        throw new ApiError('请求超时，请确认 pagent serve 仍在运行。', 0);
      }
      throw new ApiError('无法连接到 PAgent 服务，请确认 pagent serve 仍在运行。', 0);
    }
    if (response.status === 204) return null;
    const text = await response.text();
    let data = null;
    if (text) {
      try {
        data = JSON.parse(text);
      } catch {
        data = null;
      }
    }
    if (!response.ok) {
      const message =
        (data && typeof data.error === 'string' && data.error) || `请求失败（HTTP ${response.status}）`;
      throw new ApiError(message, response.status);
    }
    return data;
  } finally {
    clearTimeout(timer);
  }
}

const enc = encodeURIComponent;

export const api = {
  /** Board tasks for [from, to] (inclusive ISO dates) plus every inbox task. */
  board(from, to) {
    return request('GET', `/api/tasks${buildQuery({ from, to })}`);
  },
  createTask(payload) {
    return request('POST', '/api/tasks', payload);
  },
  patchTask(id, patch) {
    return request('PATCH', `/api/tasks/${enc(id)}`, patch);
  },
  deleteTask(id) {
    return request('DELETE', `/api/tasks/${enc(id)}`);
  },
  /** Archived tasks; `q` searches titles and notes. Resolves to `{ tasks }`. */
  archive(q) {
    return request('GET', `/api/archive${buildQuery({ q })}`);
  },
  /** Trash files; resolves to `{ entries: [{ name, trash_path, ... }] }`. */
  trash() {
    return request('GET', '/api/trash');
  },
  /** Restore one trashed task by trash file name (or task ID); resolves to the Task. */
  restoreTrash(name) {
    return request('POST', `/api/trash/${enc(name)}/restore`);
  },
  /** Permanently delete every file in the trash. */
  purgeTrash() {
    return request('DELETE', '/api/trash');
  },
  /** Permanently delete one trashed file by name. */
  purgeTrashEntry(name) {
    return request('DELETE', `/api/trash/${enc(name)}`);
  },
  check() {
    return request('GET', '/api/check');
  },
  /** Resolves to `{ labels: [{ name, color, task_count }] }`. */
  labels() {
    return request('GET', '/api/labels');
  },
  /** Resolves to `{ name, color, task_count }`. */
  createLabel(name, color) {
    return request('POST', '/api/labels', color ? { name, color } : { name });
  },
  /** Rename/recolor; resolves to `{ name, color, task_count }`. */
  patchLabel(name, patch) {
    return request('PATCH', `/api/labels/${enc(name)}`, patch);
  },
  deleteLabel(name) {
    return request('DELETE', `/api/labels/${enc(name)}`);
  },
};
