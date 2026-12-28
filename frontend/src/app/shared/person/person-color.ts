/** Colours of the people of a repository. None is orange, which says what awaits the reader. */
const COLOR_COUNT = 6;

/** The same person always gets the same colour, `--fg-person-1` to `--fg-person-6`. */
export function personColor(name: string): string {
  let hash = 0;
  for (const char of name.toLowerCase()) {
    hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  }
  return `var(--fg-person-${(hash % COLOR_COUNT) + 1})`;
}
