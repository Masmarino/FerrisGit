import { afterRenderEffect, Component, computed, DestroyRef, DOCUMENT, ElementRef, inject, input, output, signal, viewChild } from '@angular/core';
import { NgTemplateOutlet } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { Comment, FileDiff, SplitDiffRow } from '../merge-requests.service';
import { NearViewport } from '../../shared/near-viewport';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { Textarea } from '@masmarino/gabarit/textarea';
import { TranslocoPipe } from '@jsverse/transloco';
import { highlightLine } from '../../shared/code-view/highlight';
import { MarkdownView } from '../../shared/markdown-view/markdown-view';
import { authorName } from '../merge-request-presentation';
import { DiffView } from '../review-files';
import { PersonHue } from '../../shared/person/person-hue';

interface CommentThread {
  root: Comment;
  replies: Comment[];
}

type DiffLayout = 'split' | 'old' | 'new';

/** A row with its code coloured, `null` where it is shown as it is. */
interface RowView extends SplitDiffRow {
  oldHtml: string | null;
  newHtml: string | null;
}

interface HunkView {
  rows: RowView[];
  header: string | null;
}

/** Rows built at a time: a file of thousands would otherwise freeze the page when it opens. */
const ROWS_PER_STEP = 200;
const ROW_HEIGHT = 20;
/** From this width on, the discussions stand beside the code instead of between its lines. */
const MARGIN_FROM = 860;
const NOTE_GAP = 12;

/** The rows as one column shows them: the lines removed together, then those that replace them. */
export function unifiedRows(rows: SplitDiffRow[]): SplitDiffRow[] {
  const unified: SplitDiffRow[] = [];
  let removed: SplitDiffRow[] = [];
  let added: SplitDiffRow[] = [];
  const endRun = () => {
    unified.push(...removed, ...added);
    removed = [];
    added = [];
  };
  for (const row of rows) {
    if (row.kind === 'context') {
      endRun();
      unified.push(row);
      continue;
    }
    if (row.oldContent !== null) {
      removed.push({ ...row, newLine: null, newContent: null, kind: 'removed' });
    }
    if (row.newContent !== null) {
      added.push({ ...row, oldLine: null, oldContent: null, kind: 'added' });
    }
  }
  endRun();
  return unified;
}

function hunkHeader(rows: SplitDiffRow[]): string | null {
  const oldLines = rows.map((row) => row.oldLine).filter((line): line is number => line !== null);
  const newLines = rows.map((row) => row.newLine).filter((line): line is number => line !== null);
  if ((oldLines[0] ?? 1) <= 1 && (newLines[0] ?? 1) <= 1) {
    return null;
  }
  const ranges = [oldLines.length ? `-${oldLines[0]},${oldLines.length}` : null, newLines.length ? `+${newLines[0]},${newLines.length}` : null];
  return `@@ ${ranges.filter((range) => range !== null).join(' ')} @@`;
}

@Component({
  selector: 'fg-file-diff-view',
  standalone: true,
  imports: [PersonHue, MarkdownView, TranslocoPipe, NgTemplateOutlet, FormsModule, NearViewport, Avatar, Badge, Button, Textarea, GbtDateTimePipe, GbtRelativeTimePipe],
  templateUrl: './file-diff-view.html',
  styleUrl: './file-diff-view.scss',
  host: { '[class.file-diff-view--unified]': "view() === 'unified'" },
})
export class FileDiffView {
  file = input.required<FileDiff>();
  comments = input<Comment[]>([]);
  canWrite = input<boolean>(false);
  view = input<DiffView>('split');

  commentAdded = output<{ filePath: string; lineNumber: number; endLine?: number; side: 'old' | 'new'; body: string; suggestedContent?: string }>();

  replyAdded = output<{ replyToId: string; body: string }>();

  resolveToggled = output<{ commentId: string; resolved: boolean }>();

  applySuggestionClicked = output<{ commentId: string }>();

  // An added file has no old side and a deleted one no new side, so show the other as one wide column.
  // The rows are checked too, so a file whose rows contradict its change type still gets both sides.
  protected layout = computed<DiffLayout>(() => {
    const file = this.file();
    const rows = file.hunks.flatMap((hunk) => hunk.rows);
    if (file.change === 'added' && rows.every((row) => row.oldContent === null)) {
      return 'new';
    }
    if (file.change === 'deleted' && rows.every((row) => row.newContent === null)) {
      return 'old';
    }
    return 'split';
  });
  protected showOld = computed(() => this.layout() !== 'new');
  protected showNew = computed(() => this.layout() !== 'old');
  protected columnCount = computed(() => (this.layout() === 'split' ? 4 : 2));

  private shownHunks = computed(() => {
    const hunks = this.file().hunks;
    return this.view() === 'unified' && this.layout() === 'split' ? hunks.map(({ rows }) => ({ rows: unifiedRows(rows) })) : hunks;
  });

  /** Kept by row, so that building more rows doesn't colour the first ones again. */
  private colouredRows = new WeakMap<SplitDiffRow, RowView>();

  private coloured(row: SplitDiffRow): RowView {
    const known = this.colouredRows.get(row);
    if (known) {
      return known;
    }
    const path = this.file().path;
    const newHtml = row.newContent === null ? null : highlightLine(row.newContent, path);
    const oldHtml = row.oldContent === null ? null : row.oldContent === row.newContent ? newHtml : highlightLine(row.oldContent, path);
    const view = { ...row, oldHtml, newHtml };
    this.colouredRows.set(row, view);
    return view;
  }

  private builtRows = signal(typeof IntersectionObserver === 'undefined' ? Infinity : ROWS_PER_STEP);
  protected hunks = computed<HunkView[]>(() => {
    let left = this.builtRows();
    const hunks: HunkView[] = [];
    for (const { rows } of this.shownHunks()) {
      if (left <= 0) {
        break;
      }
      hunks.push({ rows: (rows.length > left ? rows.slice(0, left) : rows).map((row) => this.coloured(row)), header: hunkHeader(rows) });
      left -= rows.length;
    }
    return hunks;
  });
  /** The rows still to build, and the room they will take. One item, tracked by what is left: each step is a new element to watch. */
  protected rest = computed<{ rows: number; height: number }[]>(() => {
    const rows = this.shownHunks().reduce((total, hunk) => total + hunk.rows.length, 0) - this.builtRows();
    return rows > 0 ? [{ rows, height: rows * ROW_HEIGHT }] : [];
  });

  protected buildMore(): void {
    this.builtRows.update((rows) => rows + ROWS_PER_STEP);
  }

  // An array per key: independent root comments can anchor to the same line and side.
  protected threadsByKey = computed<Map<string, CommentThread[]>>(() => {
    const roots = this.comments().filter((c) => c.replyToId === null);
    const repliesByRoot = new Map<string, Comment[]>();
    for (const c of this.comments()) {
      if (c.replyToId !== null) {
        repliesByRoot.set(c.replyToId, [...(repliesByRoot.get(c.replyToId) ?? []), c]);
      }
    }
    const map = new Map<string, CommentThread[]>();
    for (const root of roots) {
      if (root.lineNumber === null || root.side === null) {
        continue; // General comments are shown by MergeRequestDetail.
      }
      const key = `${root.endLine ?? root.lineNumber}:${root.side}`;
      const thread = { root, replies: repliesByRoot.get(root.id) ?? [] };
      map.set(key, [...(map.get(key) ?? []), thread]);
    }
    return map;
  });

  /** Every discussion of the lines shown, in their order, for the margin. */
  protected marginThreads = computed<CommentThread[]>(() => {
    if (!this.inMargin()) {
      return [];
    }
    const seen = new Set<string>();
    return this.hunks().flatMap(({ rows }) =>
      rows.flatMap((row) =>
        [...this.threadsOf(row.oldLine, 'old'), ...this.threadsOf(row.newLine, 'new')].filter(({ root }) => {
          const first = !seen.has(root.id);
          seen.add(root.id);
          return first;
        }),
      ),
    );
  });

  private threadsOf(line: number | null, side: 'old' | 'new'): CommentThread[] {
    return line === null ? [] : (this.threadsByKey().get(`${line}:${side}`) ?? []);
  }

  protected threadsAt(lineNumber: number, side: 'old' | 'new'): CommentThread[] {
    if (this.inMargin()) {
      return [];
    }
    return this.threadsByKey().get(`${lineNumber}:${side}`) ?? [];
  }

  protected toggleResolve(thread: CommentThread): void {
    this.resolveToggled.emit({ commentId: thread.root.id, resolved: !thread.root.resolved });
  }

  // A resolved thread starts collapsed. Not persisted.
  protected expandedResolved = signal<ReadonlySet<string>>(new Set());

  protected isExpanded(rootId: string): boolean {
    return this.expandedResolved().has(rootId);
  }

  protected toggleExpanded(rootId: string): void {
    const next = new Set(this.expandedResolved());
    if (next.has(rootId)) {
      next.delete(rootId);
    } else {
      next.add(rootId);
    }
    this.expandedResolved.set(next);
  }

  // Per thread root id, otherwise a draft typed in one reply box would show up in all of them.
  protected replyDrafts = signal<Record<string, string>>({});

  protected replyBodyFor(rootId: string): string {
    return this.replyDrafts()[rootId] ?? '';
  }

  protected setReplyBody(rootId: string, value: string): void {
    this.replyDrafts.update((current) => ({ ...current, [rootId]: value }));
  }

  protected submitReply(rootId: string): void {
    const body = this.replyBodyFor(rootId).trim();
    if (!body) {
      return;
    }
    this.replyAdded.emit({ replyToId: rootId, body });
    this.setReplyBody(rootId, '');
  }

  protected composingAt = signal<{ startLine: number; endLine: number; side: 'old' | 'new' } | null>(null);
  protected newCommentBody = signal('');
  protected showSuggestionInput = signal(false);
  protected suggestionBody = signal('');
  protected selecting = signal<{ side: 'old' | 'new'; startLine: number; endLine: number } | null>(null);

  private document = inject(DOCUMENT);
  private readonly endSelection = () => this.finishSelecting();

  protected authorName = authorName;

  /** Without the indentation its lines share: beside the code there is no room for it. */
  protected withoutIndent(code: string): string {
    const lines = code.replace(/\r?\n$/, '').split('\n');
    const indents = lines.filter((line) => line.trim() !== '').map((line) => line.length - line.trimStart().length);
    const shared = indents.length ? Math.min(...indents) : 0;
    return lines.map((line) => line.slice(shared)).join('\n');
  }

  private host = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;
  private code = viewChild<ElementRef<HTMLElement>>('code');
  private wide = signal(false);
  protected inMargin = computed(() => this.wide() && this.view() === 'unified' && this.threadsByKey().size > 0);
  private resized = signal(0);
  protected noteTops = signal<Record<string, number>>({});
  /** The room the discussions take, when it is more than the code's. */
  protected notesHeight = signal(0);

  constructor() {
    inject(DestroyRef).onDestroy(() => this.document.removeEventListener('mouseup', this.endSelection));
    if (typeof ResizeObserver !== 'undefined') {
      const observer = new ResizeObserver(() => {
        this.wide.set(this.host.clientWidth >= MARGIN_FROM);
        this.resized.update((count) => count + 1);
      });
      observer.observe(this.host);
      inject(DestroyRef).onDestroy(() => observer.disconnect());
      afterRenderEffect((onCleanup) => {
        const notes = this.marginThreads().length > 0 ? this.noteElements() : [];
        notes.forEach((note) => observer.observe(note));
        onCleanup(() => notes.forEach((note) => observer.unobserve(note)));
      });
      afterRenderEffect({
        earlyRead: () => {
          this.resized();
          this.composingAt();
          this.hunks();
          return this.marginThreads().length > 0 ? this.measureNotes() : null;
        },
        write: (measured) => {
          const placed = measured();
          if (placed && JSON.stringify(placed.tops) !== JSON.stringify(this.noteTops())) {
            this.noteTops.set(placed.tops);
          }
          this.notesHeight.set(placed?.height ?? 0);
        },
      });
    }
  }

  private noteElements(): HTMLElement[] {
    return [...this.host.querySelectorAll<HTMLElement>('[data-note]')];
  }

  /** Each discussion level with the line it is about, or right under the one before when that place is taken. */
  private measureNotes(): { tops: Record<string, number>; height: number } {
    const code = this.code()?.nativeElement;
    const tops: Record<string, number> = {};
    let free = NOTE_GAP;
    if (code) {
      const origin = code.getBoundingClientRect().top;
      const heights = new Map(this.noteElements().map((note) => [note.dataset['note'], note.offsetHeight]));
      for (const { root } of this.marginThreads()) {
        const line = code.querySelector(`[data-${root.side}-line="${root.lineNumber}"]`) ?? code.querySelector(`[data-${root.side}-line="${root.endLine ?? root.lineNumber}"]`);
        const level = line ? line.getBoundingClientRect().top - origin : 0;
        const top = Math.round(Math.max(level, free));
        tops[root.id] = top;
        free = top + (heights.get(root.id) ?? 0) + NOTE_GAP;
      }
    }
    return { tops, height: Math.ceil(free) };
  }

  /** The lines an open discussion is about carry its mark. */
  private isDiscussed(row: SplitDiffRow, side: 'old' | 'new'): boolean {
    const line = side === 'old' ? row.oldLine : row.newLine;
    return line !== null && this.discussedRanges().some((range) => range.side === side && line >= range.from && line <= range.to);
  }

  private discussedRanges = computed(() =>
    [...this.threadsByKey().values()]
      .flat()
      .filter(({ root }) => !root.resolved)
      .map(({ root }) => ({ side: root.side, from: root.lineNumber!, to: root.endLine ?? root.lineNumber! })),
  );

  protected beginSelecting(lineNumber: number, side: 'old' | 'new'): void {
    this.selecting.set({ side, startLine: lineNumber, endLine: lineNumber });
    // The button can be released anywhere. Only listened to during a selection: a page shows hundreds of these components.
    this.document.addEventListener('mouseup', this.endSelection, { once: true });
  }

  protected extendSelecting(lineNumber: number, side: 'old' | 'new'): void {
    const current = this.selecting();
    if (current && current.side === side && this.shareHunk(current.startLine, lineNumber, side)) {
      this.selecting.set({ ...current, endLine: lineNumber });
    }
  }

  /** A range over the lines hidden between two hunks would comment on, and with a suggestion replace, lines nobody saw. */
  private shareHunk(first: number, second: number, side: 'old' | 'new'): boolean {
    const has = (rows: SplitDiffRow[], line: number) => rows.some((row) => (side === 'old' ? row.oldLine : row.newLine) === line);
    return this.file().hunks.some((hunk) => has(hunk.rows, first) && has(hunk.rows, second));
  }

  finishSelecting(): void {
    this.document.removeEventListener('mouseup', this.endSelection);
    const range = this.selecting();
    if (!range) {
      return;
    }
    this.resetDraft();
    this.composingAt.set({ startLine: Math.min(range.startLine, range.endLine), endLine: Math.max(range.startLine, range.endLine), side: range.side });
    this.selecting.set(null);
  }

  private resetDraft(): void {
    this.newCommentBody.set('');
    this.showSuggestionInput.set(false);
    this.suggestionBody.set('');
  }

  // The button only listens to mousedown/mouseover (drag to select a range), so Enter and Space did nothing.
  // detail === 0 means a keyboard click. A real click has already opened the compose row and must be
  // ignored here, or a multi-line selection would collapse to one line.
  protected onAddCommentClick(event: MouseEvent, lineNumber: number, side: 'old' | 'new'): void {
    if (event.detail !== 0) {
      return;
    }
    this.beginSelecting(lineNumber, side);
    this.finishSelecting();
  }

  protected isSelecting(lineNumber: number, side: 'old' | 'new'): boolean {
    const range = this.selecting();
    if (!range || range.side !== side) {
      return false;
    }
    const startLine = Math.min(range.startLine, range.endLine);
    const endLine = Math.max(range.startLine, range.endLine);
    return lineNumber >= startLine && lineNumber <= endLine;
  }

  protected cancelComposing(): void {
    this.composingAt.set(null);
    this.resetDraft();
  }

  protected toggleSuggestionInput(): void {
    const target = this.composingAt();
    if (!target) {
      return;
    }
    const next = !this.showSuggestionInput();
    this.showSuggestionInput.set(next);
    if (next && !this.suggestionBody().trim()) {
      this.suggestionBody.set(this.originalRangeContent(target));
    }
  }

  private originalRangeContent(target: { startLine: number; endLine: number; side: 'old' | 'new' }): string {
    const rows = this.file().hunks.flatMap((h) => h.rows);
    return rows
      .filter((r) => {
        const line = target.side === 'old' ? r.oldLine : r.newLine;
        return line !== null && line >= target.startLine && line <= target.endLine;
      })
      .map((r) => (target.side === 'old' ? r.oldContent : r.newContent) ?? '')
      .join('');
  }

  protected submitComment(): void {
    const target = this.composingAt();
    const body = this.newCommentBody().trim();
    if (!target || !body) {
      return;
    }
    const suggestedContent = this.showSuggestionInput() ? this.suggestionBody() : undefined;
    this.commentAdded.emit({
      filePath: this.file().path,
      lineNumber: target.startLine,
      endLine: target.endLine !== target.startLine ? target.endLine : undefined,
      side: target.side,
      body,
      suggestedContent,
    });
    this.composingAt.set(null);
    this.resetDraft();
  }

  protected isComposeRowAt(lineNumber: number, side: 'old' | 'new'): boolean {
    const target = this.composingAt();
    return target !== null && target.side === side && lineNumber === target.endLine;
  }

  protected rowClass(row: SplitDiffRow): string {
    const base = `file-diff-view__row file-diff-view__row--${row.kind}`;
    const selecting = this.isSelecting(row.oldLine ?? -1, 'old') || this.isSelecting(row.newLine ?? -1, 'new');
    return `${base}${selecting ? ' file-diff-view__row--selecting' : ''}${this.isDiscussed(row, 'old') ? ' file-diff-view__row--discussed-old' : ''}${this.isDiscussed(row, 'new') ? ' file-diff-view__row--discussed-new' : ''}`;
  }

  // Background colour alone is invisible to colourblind readers, so changed lines get a literal +/-.
  // Per side, because a 'modified' row pairs a removed old line with an added new one.
  protected oldPrefix(row: SplitDiffRow): string {
    return row.oldContent !== null && (row.kind === 'removed' || row.kind === 'modified') ? '-' : ' ';
  }

  protected newPrefix(row: SplitDiffRow): string {
    return row.newContent !== null && (row.kind === 'added' || row.kind === 'modified') ? '+' : ' ';
  }

  // Each side is tinted on its own: on a 'modified' row the old half is a removal, the new half an addition.
  // A half with no content is 'empty'.
  protected oldTone(row: SplitDiffRow): 'removed' | 'context' | 'empty' {
    if (row.oldContent === null) {
      return 'empty';
    }
    return this.oldPrefix(row) === '-' ? 'removed' : 'context';
  }

  protected newTone(row: SplitDiffRow): 'added' | 'context' | 'empty' {
    if (row.newContent === null) {
      return 'empty';
    }
    return this.newPrefix(row) === '+' ? 'added' : 'context';
  }
}
