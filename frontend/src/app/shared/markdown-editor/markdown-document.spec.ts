import { readMarkdown, survivesEditing, writeMarkdown } from './markdown-document';

const rewritten = (markdown: string) => writeMarkdown(readMarkdown(markdown));

describe('markdown document', () => {
  // Written back to the letter.
  it.each([
    ['paragraphs', 'Bonjour\n\nà tous'],
    ['a line break', 'un\\\ndeux'],
    ['marks', '**gras** *italique* ~~barré~~ `code` et c**d**e'],
    ['code that holds marks or backticks', '`a*b` et `` a`b ``'],
    ['code in a link and in bold', '[`nom`](https://a.b) **`x`**'],
    ['headings', '# A\n\n## B\n\n### C\n\n###### F'],
    ['nested lists', '- a\n- b\n  - c\n    - d\n- e'],
    ['ordered lists', '5. a\n6. b\n   - c\n7. d'],
    ['a long ordered list', '9.  a\n10. b\n\n    suite'],
    ['a list that starts elsewhere than 1 under an item', '- a\n\n  3. b\n- c'],
    ['task lists', '- [ ] a\n- [x] b\n  - [ ] c'],
    ['two lists in a row', '- a\n\n* [ ] b\n\n- c'],
    ['quotes', '> a\n>\n> - b'],
    ['code blocks', '```rust\nfn main() {\n    a();\n}\n```'],
    ['code blocks that hold a fence', '````md\n```\nx\n```\n````'],
    ['code blocks with blank ends', '```\n\n  x\n\n```'],
    ['code blocks in a list', '1. a\n\n   ```sh\n   ls\n   ```\n2. b'],
    ['links', '[t](https://a.b "titre") <https://x.y/z_a> [r](/docs/a#b)'],
    ['images', 'texte ![alt](https://a.b/c.png "t") fin\n\n[![b](https://a/b.svg)](https://c.d)'],
    ['tables', '| a | b |\n| --- | :-: |\n| 1 | **2** |\n| x \\| y | `z`<br>w |'],
    ['rules', 'a\n\n---\n\nb'],
    ['escaped signs', '\\*pas italique\\* # x snake_case a < b && c'],
    ['starts of line', '2024\\. bonne année\n\n\\- pas une liste\n\n\\# pas un titre\n\n2\\.\n\nun\\\n\\+ deux'],
    ['text that looks like HTML', 'Vec\\<u8> et \\&copy;'],
    ['references', '@alice voir #12 et !3'],
  ])('keeps %s as they are', (_name, markdown) => {
    expect(rewritten(markdown)).toBe(markdown);
    expect(survivesEditing(markdown)).toBe(true);
  });

  it.each([
    ['one paragraph on several lines', 'un\ndeux', 'un deux'],
    ['loose lists', '- a\n\n- b', '- a\n- b'],
    ['underlined headings', 'Titre\n===\n\ntexte', '# Titre\n\ntexte'],
    ['bare addresses', 'voir https://x.y/z_a', 'voir <https://x.y/z_a>'],
    ['indented code', '    a\n    b', '```\na\nb\n```'],
    ['no text', '', ''],
  ])('writes %s its own way, for the same result', (_name, markdown, expected) => {
    expect(rewritten(markdown)).toBe(expected);
    expect(survivesEditing(markdown)).toBe(true);
  });

  it.each([
    ['raw HTML blocks', '<details>\n<summary>S</summary>\n\ntexte\n\n</details>'],
    ['raw HTML in the text', 'appuyez sur <kbd>Ctrl</kbd>'],
    ['comments', '<!-- note -->\n\nok'],
    ['links defined apart', '[a][1]\n\n[1]: https://a.b'],
    ['lists that mix tasks and items', '- [ ] a\n- b'],
    ['numbered tasks', '1. [ ] a'],
    ['links the editor refuses', '[x](javascript:alert)'],
    ['a bottomless nesting', '>'.repeat(20000) + ' a'],
  ])('says it cannot keep %s', (_name, markdown) => {
    expect(survivesEditing(markdown)).toBe(false);
  });
});
