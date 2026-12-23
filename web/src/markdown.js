// Markdown rendering for task notes. Raw HTML is always passed through
// DOMPurify before it reaches the page.
import { Marked } from 'marked';
import DOMPurify from 'dompurify';

const marked = new Marked({ gfm: true, breaks: true });

const purifier =
  typeof window !== 'undefined' && typeof DOMPurify === 'function' && typeof DOMPurify.sanitize !== 'function'
    ? DOMPurify(window)
    : DOMPurify;

let hookInstalled = false;
function installHook() {
  if (hookInstalled || typeof purifier.addHook !== 'function') return;
  hookInstalled = true;
  purifier.addHook('afterSanitizeAttributes', (node) => {
    if (node.tagName === 'A' && node.hasAttribute('href')) {
      node.setAttribute('target', '_blank');
      node.setAttribute('rel', 'noopener noreferrer');
    }
    // The only form control allowed to survive is the disabled checkbox that
    // marked emits for GFM task lists. Everything else is display-only too.
    if (node.tagName === 'INPUT') {
      const type = (node.getAttribute('type') || '').toLowerCase();
      if (type !== 'checkbox') {
        node.remove();
        return;
      }
      for (const attr of [...node.attributes]) {
        if (!['type', 'checked', 'disabled', 'class'].includes(attr.name.toLowerCase())) {
          node.removeAttribute(attr.name);
        }
      }
      node.setAttribute('disabled', '');
      node.setAttribute('class', 'task-checkbox');
    }
  });
}

const SANITIZE_OPTIONS = {
  FORBID_TAGS: [
    'style',
    'script',
    'iframe',
    'object',
    'embed',
    'form',
    'button',
    'textarea',
    'select',
    'option',
    'link',
    'meta',
    'base',
    'svg',
    'math',
  ],
  FORBID_ATTR: ['style'],
  ALLOW_DATA_ATTR: false,
};

/** Sanitize an HTML string, keeping a conservative set of formatting tags. */
export function sanitizeHtml(html) {
  if (!html) return '';
  installHook();
  return purifier.sanitize(String(html), SANITIZE_OPTIONS);
}

/** Render Markdown to sanitized HTML. */
export function renderMarkdown(markdown) {
  if (markdown == null) return '';
  const text = String(markdown);
  if (!text.trim()) return '';
  installHook();
  const raw = marked.parse(text);
  return purifier.sanitize(raw, SANITIZE_OPTIONS);
}
