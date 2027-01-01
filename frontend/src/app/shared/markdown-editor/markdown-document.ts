import { Extensions, getSchema } from '@tiptap/core';
import { Code } from '@tiptap/extension-code';
import { Image } from '@tiptap/extension-image';
import { TaskItem, TaskList } from '@tiptap/extension-list';
import { TableKit } from '@tiptap/extension-table';
import { DOMParser as DocumentParser, Node } from '@tiptap/pm/model';
import StarterKit from '@tiptap/starter-kit';
import { marked } from 'marked';
import { defaultMarkdownSerializer, MarkdownSerializer, MarkdownSerializerState } from 'prosemirror-markdown';

/** What the visual editor can hold: what Markdown writes, and nothing it can't. */
export const MARKDOWN_EXTENSIONS: Extensions = [
  // Markdown has no underline.
  StarterKit.configure({ underline: false, code: false, link: { openOnClick: false, defaultProtocol: 'https' } }),
  // Tiptap refuses any other mark on code, which would drop the link of [`name`](url). The low priority keeps the
  // backticks innermost, where Markdown needs them.
  Code.extend({ excludes: '', priority: 10 }),
  Image.configure({ inline: true }),
  TaskList,
  TaskItem.configure({ nested: true }),
  TableKit.configure({ table: { resizable: false } }),
];

const schema = getSchema(MARKDOWN_EXTENSIONS);

const toHtml = (markdown: string): string => marked.parse(markdown, { async: false }) as string;

/** An inert document: no script runs and no image loads while it is read. */
const toDocument = (html: string): Document => new DOMParser().parseFromString(html, 'text/html');

const taskBox = (item: Element): HTMLInputElement | null => item.querySelector<HTMLInputElement>(':scope > input[type="checkbox"], :scope > p:first-child > input[type="checkbox"]');

/**
 * Reads Markdown with the parser that displays it, so that the editor shows what the page will. Only what the schema
 * names gets through: the rest of a raw HTML is dropped, see `survivesEditing`.
 */
export function readMarkdown(markdown: string): Node {
  const { body } = toDocument(toHtml(markdown));
  for (const list of Array.from(body.querySelectorAll('ul'))) {
    const items = Array.from(list.children);
    if (items.length && items.every(taskBox)) {
      list.setAttribute('data-type', 'taskList');
      for (const item of items) {
        const box = taskBox(item)!;
        item.setAttribute('data-type', 'taskItem');
        item.setAttribute('data-checked', String(box.checked));
        box.remove();
      }
    }
  }
  for (const code of Array.from(body.querySelectorAll('pre > code'))) {
    code.textContent = code.textContent!.replace(/\n$/, '');
  }
  return DocumentParser.fromSchema(schema).parse(body);
}

/** What would open a list, a quote, a heading, a rule or a table at the start of a line. */
const escapeLineStart = (text: string): string => text.replace(/^(\d+)([.)])(?=\s|$)/, '$1\\$2').replace(/^(?:[>|]|[+\-=#:]+(?=\s|$))/, '\\$&');

const isList = (node: Node | null | undefined, ...types: string[]): boolean => !!node && types.includes(node.type.name);

/** True for every other list of a run of them: Markdown would join two lists that use the same marker. */
function alternates(parent: Node, index: number, ...types: string[]): boolean {
  let run = 0;
  while (index - run > 0 && isList(parent.child(index - run - 1), ...types)) {
    run++;
  }
  return run % 2 === 1;
}

function writeBullets(state: MarkdownSerializerState, node: Node, parent: Node, index: number): void {
  const marker = alternates(parent, index, 'bulletList', 'taskList') ? '*' : '-';
  state.renderList(node, '  ', (item) => (node.type.name === 'taskList' ? `${marker} [${node.child(item).attrs['checked'] ? 'x' : ' '}] ` : `${marker} `));
}

/** One line per row, as GitHub's tables want: a break is a `<br>`, and the first row is the header. */
function writeTable(state: MarkdownSerializerState, table: Node): void {
  const line = (cells: string[]) => `| ${cells.join(' | ')} |`;
  const rows = table.children.map((row) => row.children.map((cell) => serializer.serialize(cell).trim().replace(/\\?\n+/g, '<br>').replace(/\|/g, '\\|')));
  const head = table.child(0);
  const rules = head.children.map(({ attrs }) => (({ left: ':--', center: ':-:', right: '--:' }) as Record<string, string>)[attrs['align']] ?? '---');
  if (head.firstChild?.type.name !== 'tableHeader') {
    rows.unshift(rules.map(() => ''));
  }
  state.text([line(rows[0]), line(rules), ...rows.slice(1).map(line)].join('\n'), false);
  state.closeBlock(table);
}

const { nodes, marks } = defaultMarkdownSerializer;

const serializer: MarkdownSerializer = new MarkdownSerializer(
  {
    paragraph: nodes['paragraph'],
    heading: nodes['heading'],
    blockquote: nodes['blockquote'],
    horizontalRule: nodes['horizontal_rule'],
    image: nodes['image'],
    bulletList: writeBullets,
    taskList: writeBullets,
    listItem: nodes['list_item'],
    taskItem: nodes['list_item'],
    table: writeTable,
    orderedList(state, node, parent, index) {
      const start = (node.attrs['start'] as number | null) ?? 1;
      const end = alternates(parent, index, 'orderedList') ? ') ' : '. ';
      const width = String(start + node.childCount - 1).length + end.length;
      if (start !== 1) {
        // Only a list that starts at 1 can follow a paragraph without a blank line. Missing from the types too.
        (state as unknown as { flushClose(size: number): void }).flushClose(2);
      }
      state.renderList(node, ' '.repeat(width), (item) => `${start + item}${end}`.padEnd(width));
    },
    codeBlock(state, node) {
      // Longer than any run of backticks inside.
      const longest = Math.max(2, ...Array.from(node.textContent.matchAll(/`{3,}/g), ([run]) => run.length));
      const fence = '`'.repeat(longest + 1);
      state.write(`${fence}${node.attrs['language'] ?? ''}\n`);
      state.text(node.textContent, false);
      state.write('\n');
      state.write(fence);
      state.closeBlock(node);
    },
    hardBreak(state, _node, parent, index) {
      // A break that nothing follows would show its backslash, and a heading holds on one line.
      if (parent.children.slice(index + 1).some((next) => next.type.name !== 'hardBreak')) {
        state.write(parent.type.name === 'heading' ? ' ' : '\\\n');
      }
    },
    text(state, node, parent, index) {
      // Set by the link around it, and missing from the types: an address between < and > is written as it is.
      if ((state as unknown as { inAutolink?: boolean }).inAutolink) {
        state.text(node.text!, false);
        return;
      }
      const startsLine = index === 0 || parent.child(index - 1).type.name === 'hardBreak';
      state.text(startsLine ? escapeLineStart(state.esc(node.text!.trimStart())) : state.esc(node.text!), false);
    },
  },
  { bold: marks['strong'], italic: marks['em'], strike: { open: '~~', close: '~~', mixable: true, expelEnclosingWhitespace: true }, link: marks['link'], code: marks['code'] },
  // Typed text that looks like a tag or an entity stays text.
  { escapeExtraCharacters: /<(?=[a-z/!?])|&(?=#?\w+;)/gi },
);

export const writeMarkdown = (document: Node): string => serializer.serialize(document, { tightLists: true });

const MARKS = new Set(['STRONG', 'EM', 'DEL', 'CODE', 'A']);
const TRANSPARENT = new Set(['THEAD', 'TBODY']);

const openingTag = (element: Element): string => `<${element.localName}${element.getAttributeNames().sort().map((name) => ` ${name}="${element.getAttribute(name)}"`).join('')}>`;

/** What a Markdown text shows, without what changes nothing to it: spaces, the order of the marks, loose or tight lists. */
function rendering(markdown: string): string {
  const out: string[] = [];
  let atStart = true;
  let inParagraph = false;
  let space = false;
  const block = (tag: string) => {
    out.push(tag);
    atStart = true;
    inParagraph = false;
    space = false;
  };
  const inline = (content: string) => {
    if (!inParagraph) {
      out.push('<p>');
      inParagraph = true;
    } else if (space && !atStart) {
      out.push(' ');
    }
    out.push(content);
    atStart = false;
    space = false;
  };
  const visit = (node: globalThis.Node, active: string[]): void => {
    if (node.nodeType === 3) {
      for (const part of node.textContent!.split(/(\s+)/)) {
        if (part.trim()) {
          inline([...active].sort().join('') + part);
        } else if (part) {
          space = true;
        }
      }
      return;
    }
    if (node.nodeType !== 1) {
      block(`<!--${node.textContent}-->`);
      return;
    }
    const element = node as Element;
    const children = (marks = active) => element.childNodes.forEach((child) => visit(child, marks));
    if (element.tagName === 'P') {
      inParagraph = false;
      atStart = true;
      children();
      inParagraph = false;
    } else if (element.tagName === 'PRE') {
      block(`<pre>${element.firstElementChild?.className}\n${element.textContent!.replace(/\n$/, '')}`);
    } else if (MARKS.has(element.tagName)) {
      children([...active, openingTag(element)]);
    } else if (element.tagName === 'BR' || element.tagName === 'IMG' || element.tagName === 'INPUT') {
      inline(openingTag(element));
      atStart = element.tagName !== 'IMG';
    } else if (TRANSPARENT.has(element.tagName)) {
      children();
    } else {
      block(openingTag(element));
      children();
      block(`</${element.localName}>`);
    }
  };
  toDocument(`<body>${toHtml(markdown)}`).body.childNodes.forEach((node) => visit(node, []));
  return out.join('\u0000');
}

/**
 * Whether the editor can take this Markdown and give it back whole. Raw HTML, a comment or a link defined apart don't
 * survive, for example: such a text has to be edited as it is written.
 */
export function survivesEditing(markdown: string): boolean {
  try {
    const definitions = Object.keys(marked.lexer(markdown).links);
    return !definitions.length && rendering(markdown) === rendering(writeMarkdown(readMarkdown(markdown)));
  } catch {
    // Thousands of nested levels: `marked` and ProseMirror both call themselves for each.
    return false;
  }
}
