// Small stacking toast notifications. Errors stay a little longer.

function ensureContainer() {
  let container = document.getElementById('toasts');
  if (!container) {
    container = document.createElement('div');
    container.id = 'toasts';
    container.className = 'toasts';
    container.setAttribute('aria-live', 'polite');
    document.body.appendChild(container);
  }
  return container;
}

export function toast(message, kind = 'info', { duration } = {}) {
  const container = ensureContainer();
  const node = document.createElement('div');
  node.className = `toast toast-${kind}`;
  node.setAttribute('role', kind === 'error' ? 'alert' : 'status');

  const text = document.createElement('span');
  text.className = 'toast-msg';
  text.textContent = String(message);

  const close = document.createElement('button');
  close.type = 'button';
  close.className = 'toast-close';
  close.setAttribute('aria-label', '关闭通知');
  close.textContent = '×';

  node.append(text, close);
  container.appendChild(node);

  while (container.children.length > 5) {
    container.firstElementChild.remove();
  }

  let removed = false;
  const remove = () => {
    if (removed) return;
    removed = true;
    node.classList.add('toast-out');
    setTimeout(() => node.remove(), 200);
  };
  close.addEventListener('click', remove);
  const ms = duration ?? (kind === 'error' ? 5200 : 3200);
  setTimeout(remove, ms);
  return remove;
}
