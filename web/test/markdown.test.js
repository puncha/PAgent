import { describe, expect, it } from 'vitest';
import { renderMarkdown, sanitizeHtml } from '../src/markdown.js';

describe('renderMarkdown', () => {
  it('renders common Markdown constructs', () => {
    const html = renderMarkdown('# 标题\n\n**加粗** 和 *斜体*，还有 `code`。\n\n- 第一项\n- 第二项\n\n1. 一\n2. 二');
    expect(html).toContain('<h1>标题</h1>');
    expect(html).toContain('<strong>加粗</strong>');
    expect(html).toContain('<em>斜体</em>');
    expect(html).toContain('<code>code</code>');
    expect(html).toContain('<li>第一项</li>');
    expect(html).toContain('<ol>');
  });

  it('renders task lists and tables (GFM)', () => {
    const tasks = renderMarkdown('- [x] 已完成\n- [ ] 未完成');
    expect(tasks).toContain('type="checkbox"');
    expect(tasks).toContain('checked');
    expect(tasks).toContain('未完成');

    const table = renderMarkdown('| 列 | 值 |\n| --- | --- |\n| a | b |');
    expect(table).toContain('<table>');
    expect(table).toContain('<th>列</th>');
    expect(table).toContain('<td>b</td>');
  });

  it('turns single newlines into line breaks and preserves paragraphs', () => {
    expect(renderMarkdown('第一行\n第二行')).toContain('<br');
    expect(renderMarkdown('第一段\n\n第二段')).toContain('<p>第二段</p>');
  });

  it('keeps Obsidian-style wikilinks as plain text', () => {
    const html = renderMarkdown('参考 [[某篇笔记]] 和 [[目标|别名]]');
    expect(html).toContain('[[某篇笔记]]');
    expect(html).toContain('[[目标|别名]]');
  });

  it('returns an empty string for empty input', () => {
    expect(renderMarkdown('')).toBe('');
    expect(renderMarkdown('   \n  ')).toBe('');
    expect(renderMarkdown(null)).toBe('');
    expect(renderMarkdown(undefined)).toBe('');
  });

  it('opens links in a new tab safely', () => {
    const html = renderMarkdown('[示例](https://example.com/path?a=1&b=2)');
    expect(html).toContain('href="https://example.com/path?a=1&amp;b=2"');
    expect(html).toContain('target="_blank"');
    expect(html).toContain('rel="noopener noreferrer"');
  });

  it('strips script tags, event handlers and dangerous URLs', () => {
    const html = renderMarkdown(
      [
        '<script>alert("xss")</script>',
        '',
        '<img src="x" onerror="alert(1)">',
        '',
        '<a href="javascript:alert(1)">点我</a>',
        '',
        '[恶意链接](javascript:alert(2))',
        '',
        '[数据链接](data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==)',
        '',
        '<div onclick="steal()" style="position:fixed">块</div>',
        '',
        '<iframe src="https://evil.example"></iframe>',
        '',
        '<svg><script>alert(3)</script></svg>',
      ].join('\n'),
    );
    expect(html).not.toMatch(/<script/i);
    expect(html).not.toMatch(/onerror/i);
    expect(html).not.toMatch(/onclick/i);
    expect(html).not.toMatch(/javascript:/i);
    expect(html).not.toMatch(/data:text\/html/i);
    expect(html).not.toMatch(/<iframe/i);
    expect(html).not.toMatch(/style=/i);
    expect(html).not.toMatch(/<svg/i);
  });

  it('forbids form controls and embedded content even in raw HTML', () => {
    const html = renderMarkdown(
      '<form action="/x"><input name="q"><button>提交</button></form><link rel="stylesheet" href="x.css"><meta http-equiv="refresh" content="0"><base href="https://evil.example/">',
    );
    expect(html).not.toMatch(/<form/i);
    expect(html).not.toMatch(/<input/i);
    expect(html).not.toMatch(/<button/i);
    expect(html).not.toMatch(/<link/i);
    expect(html).not.toMatch(/<meta/i);
    expect(html).not.toMatch(/<base/i);
  });

  it('drops data-* attributes', () => {
    const html = renderMarkdown('<span data-secret="x" title="ok">文本</span>');
    expect(html).not.toContain('data-secret');
    expect(html).toContain('文本');
  });

  it('escapes HTML that looks like markup inside inline text', () => {
    const html = renderMarkdown('比较 1 < 2 且 3 > 2');
    expect(html).toContain('1 &lt; 2');
    expect(html).not.toMatch(/<2/);
  });
});

describe('sanitizeHtml', () => {
  it('removes scripts and handlers from arbitrary HTML', () => {
    const html = sanitizeHtml('<p>安全</p><img src="x" onerror="alert(1)"><script>bad()</script>');
    expect(html).toContain('<p>安全</p>');
    expect(html).toContain('<img src="x">');
    expect(html).not.toContain('onerror');
    expect(html).not.toMatch(/<script/i);
  });

  it('handles empty input', () => {
    expect(sanitizeHtml('')).toBe('');
    expect(sanitizeHtml(null)).toBe('');
  });
});
