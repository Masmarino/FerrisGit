import { FileDiff, SplitDiffRow } from './merge-requests.service';

export interface LineCount {
  added: number;
  removed: number;
}

export function changedLines(file: FileDiff): LineCount {
  const count: LineCount = { added: 0, removed: 0 };
  for (const { rows } of file.hunks) {
    for (const row of rows) {
      if (row.kind !== 'context') {
        count.added += row.newContent === null ? 0 : 1;
        count.removed += row.oldContent === null ? 0 : 1;
      }
    }
  }
  return count;
}

/** Rows once removed and added lines each have their own. */
export function unifiedRowCount(rows: SplitDiffRow[]): number {
  return rows.reduce((total, row) => total + (row.kind !== 'context' && row.oldContent !== null && row.newContent !== null ? 2 : 1), 0);
}

const TEST = /(^|\/)(tests?|__tests__|spec|e2e|fixtures)\/|[._-](test|spec|stories)\.[^/]+$|(^|\/)test_[^/]+$/i;
const DOCUMENTATION = /(^|\/)docs?\/|\.(md|mdx|rst|adoc|txt)$|(^|\/)(LICENSE|CHANGELOG|README)[^/]*$/i;
const GENERATED = /(^|\/)([^/]*[.-]lock(\.(json|ya?ml))?|go\.sum|npm-shrinkwrap\.json)$|\.(min\.(js|css)|map|snap)$|(^|\/)(dist|vendor|generated)\//i;
const SETTINGS = /\.(json|ya?ml|toml|ini|cfg|conf|properties)$|(^|\/)(\.[^/]+|Dockerfile|Makefile)$/i;

/** What to read first: the code, then its settings, its tests, its documentation, and last what a tool wrote. */
function rank(file: FileDiff): number {
  if (file.change === 'binary' || GENERATED.test(file.path)) return 4;
  if (TEST.test(file.path)) return 2;
  if (DOCUMENTATION.test(file.path)) return 3;
  return SETTINGS.test(file.path) ? 1 : 0;
}

/** Within a rank the files keep the order they come in, so that those of a folder stay together. */
export function inReadingOrder(files: FileDiff[]): FileDiff[] {
  return files
    .map((file, index) => ({ file, index, rank: rank(file) }))
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map(({ file }) => file);
}

/** Changes when the file's changed lines do, whatever unchanged lines are shown around them. */
export function fingerprint(file: FileDiff): string {
  let hash = 5381;
  const add = (text: string) => {
    for (let i = 0; i < text.length; i++) {
      hash = (Math.imul(hash, 33) ^ text.charCodeAt(i)) >>> 0;
    }
  };
  add(`${file.change}:${file.hunks.length === 0 ? file.hiddenRows : ''}`);
  for (const { rows } of file.hunks) {
    for (const row of rows) {
      if (row.kind !== 'context') {
        add(`-${row.oldContent ?? ''}+${row.newContent ?? ''}`);
      }
    }
  }
  return hash.toString(36);
}

/** The files read in a merge request, by path, with the fingerprint they were read with. Kept in this browser only. */
export type ReadFiles = Record<string, string>;

const storageKey = (mergeRequestId: string) => `fg-read-files:${mergeRequestId}`;

export function loadReadFiles(mergeRequestId: string): ReadFiles {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(storageKey(mergeRequestId)) ?? '{}');
    return stored !== null && typeof stored === 'object' ? (stored as ReadFiles) : {};
  } catch {
    return {};
  }
}

export function saveReadFiles(mergeRequestId: string, files: ReadFiles): void {
  try {
    if (Object.keys(files).length === 0) {
      localStorage.removeItem(storageKey(mergeRequestId));
    } else {
      localStorage.setItem(storageKey(mergeRequestId), JSON.stringify(files));
    }
  } catch {
    // Full or refused storage: the marks last as long as the page.
  }
}

export type DiffView = 'unified' | 'split';

const VIEW_KEY = 'fg-diff-view';

export function loadDiffView(): DiffView {
  return localStorage.getItem(VIEW_KEY) === 'split' ? 'split' : 'unified';
}

export function saveDiffView(view: DiffView): void {
  try {
    localStorage.setItem(VIEW_KEY, view);
  } catch {
    // Same as above: the choice lasts as long as the page.
  }
}
