import { InjectionToken, Signal } from '@angular/core';

/** The path of the repository whose issues `#12` links to. Without it, `#12` and `@name` are plain text. */
export const REFERENCES_REPOSITORY = new InjectionToken<Signal<readonly string[] | null>>('REFERENCES_REPOSITORY');

export const issuesUrl = (path: readonly string[]): string => `/repositories/${path.map(encodeURIComponent).join('/')}/-/issues`;

/** Same rules as the server: neither an address, nor a package, nor an anchor. */
const REFERENCE = /(?<![\p{L}\p{N}_\-./@])@(?<name>[A-Za-z0-9_-]+)(?![/@\p{L}\p{N}])|(?<![\p{L}\p{N}_/&#])#(?<number>[1-9]\d{0,8})(?![\p{L}\p{N}_])/gu;

/** Turns `#12` into a link under `issues` and sets `@name` off, outside links and code. */
export function markReferences(root: DocumentFragment, issues: string): void {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const texts: Text[] = [];
  while (walker.nextNode()) {
    const text = walker.currentNode as Text;
    if (!text.parentElement?.closest('a, code, pre, kbd, samp')) {
      texts.push(text);
    }
  }
  for (const text of texts) {
    const parts: (Node | string)[] = [];
    let end = 0;
    for (const match of text.data.matchAll(REFERENCE)) {
      const number = match.groups!['number'];
      const element = document.createElement(number ? 'a' : 'strong');
      element.textContent = match[0];
      if (number) {
        element.setAttribute('href', `${issues}/${number}`);
      }
      parts.push(text.data.slice(end, match.index), element);
      end = match.index + match[0].length;
    }
    if (parts.length) {
      text.replaceWith(...parts, text.data.slice(end));
    }
  }
}
