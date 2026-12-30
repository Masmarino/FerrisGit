import { computed, inject, linkedSignal, Signal, signal } from '@angular/core';
import { BadgeVariant } from '@masmarino/gabarit/badge';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { t } from '../shared/i18n/translator';
import { Comment, FileDiff, MergeRequestsService } from './merge-requests.service';
import { changedLines, DiffView, fingerprint, inReadingOrder, LineCount, loadDiffView, loadReadFiles, ReadFiles, saveDiffView, saveReadFiles, unifiedRowCount } from './review-files';

interface FileChangePresentation {
  label: string;
  variant: BadgeVariant;
  icon: string;
}

const FILE_CHANGES: Record<FileDiff['change'], FileChangePresentation> = {
  added: {
    get label() {
      return t('mergeRequests.changes.added');
    },
    variant: 'success',
    icon: 'plus',
  },
  modified: {
    get label() {
      return t('mergeRequests.changes.modified');
    },
    variant: 'info',
    icon: 'pencil',
  },
  deleted: {
    get label() {
      return t('mergeRequests.changes.deleted');
    },
    variant: 'error',
    icon: 'x',
  },
  binary: {
    get label() {
      return t('mergeRequests.changes.binary');
    },
    variant: 'neutral',
    icon: 'file',
  },
  too_large: {
    get label() {
      return t('mergeRequests.changes.too_large');
    },
    variant: 'neutral',
    icon: 'file',
  },
};

export interface DiffEntry {
  file: FileDiff;
  directory: string;
  name: string;
  change: FileChangePresentation;
  comments: Comment[];
  /** What the rows will take on screen, so that the page keeps its length while they aren't built. */
  height: number;
  /** Too long to be sent with the others: shown when asked for. */
  tooLong: boolean;
  lines: LineCount;
  read: boolean;
}

const NO_COMMENTS: Comment[] = [];
const ROW_HEIGHT = 20;

/** The files of a merge request and where the reader is in them. Created in an injection context. */
export class FileReview {
  private mergeRequests = inject(MergeRequestsService);
  private toast = inject(GbtToastService);

  /** `null` until loaded. */
  readonly diffs = signal<FileDiff[] | null>(null);
  /** The files being fetched on their own, by path. */
  readonly loading = signal<ReadonlySet<string>>(new Set());
  readonly view = signal<DiffView>(loadDiffView());

  /** What each file held when the page got it: asking for more of its lines doesn't make it another one to read. */
  private fingerprints = signal<ReadonlyMap<string, string>>(new Map());
  private readFiles = signal<ReadFiles>({});
  /** The file the reader went to, or scrolled to. */
  readonly picked = signal<string | null>(null);

  /** Reading the comments again gives new objects: a file whose comments are the same keeps its array, and isn't drawn again. */
  private commentsByFile = linkedSignal<Comment[], Map<string, Comment[]>>({
    source: () => this.comments(),
    computation: (comments, previous) => {
      const byFile = new Map<string, Comment[]>();
      for (const comment of comments) {
        if (comment.filePath !== null) {
          byFile.set(comment.filePath, [...(byFile.get(comment.filePath) ?? []), comment]);
        }
      }
      for (const [path, current] of byFile) {
        const before = previous?.value.get(path);
        if (before && JSON.stringify(before) === JSON.stringify(current)) {
          byFile.set(path, before);
        }
      }
      return byFile;
    },
  });

  readonly entries = computed<DiffEntry[]>(() => {
    const comments = this.commentsByFile();
    const read = this.readFiles();
    const fingerprints = this.fingerprints();
    const unified = this.view() === 'unified';
    return inReadingOrder(this.diffs() ?? []).map((file) => ({
      file,
      directory: file.path.slice(0, file.path.lastIndexOf('/') + 1),
      name: file.path.slice(file.path.lastIndexOf('/') + 1),
      change: FILE_CHANGES[file.change] ?? { label: file.change, variant: 'neutral', icon: 'file' },
      comments: comments.get(file.path) ?? NO_COMMENTS,
      height: file.hunks.reduce((total, hunk) => total + (unified ? unifiedRowCount(hunk.rows) : hunk.rows.length) + 1, 0) * ROW_HEIGHT,
      tooLong: file.change !== 'binary' && file.hunks.length === 0 && file.hiddenRows > 0,
      lines: changedLines(file),
      read: fingerprints.has(file.path) && read[file.path] === fingerprints.get(file.path),
    }));
  });

  /** The file on screen, or the first one still to read. */
  readonly current = computed(() => this.picked() ?? (this.entries().find((entry) => !entry.read) ?? this.entries()[0])?.file.path ?? null);

  readonly changedLineCount = computed(() => {
    const entries = this.entries();
    const sum = (of: keyof LineCount) => entries.reduce((total, entry) => total + entry.lines[of], 0);
    return entries.length === 0 ? null : { additions: sum('added'), deletions: sum('removed') };
  });

  constructor(
    private mergeRequestId: () => string,
    private comments: Signal<Comment[]>,
  ) {}

  open(diffs: FileDiff[]): void {
    this.readFiles.set(loadReadFiles(this.mergeRequestId()));
    this.fingerprints.set(new Map(diffs.map((file) => [file.path, fingerprint(file)])));
    this.diffs.set(diffs);
  }

  setView(view: DiffView): void {
    this.view.set(view);
    saveDiffView(view);
  }

  setRead(path: string, read: boolean): void {
    this.readFiles.update(({ [path]: _, ...others }) => (read ? { ...others, [path]: this.fingerprints().get(path)! } : others));
    saveReadFiles(this.mergeRequestId(), this.readFiles());
  }

  /** Shows a file that was too long to come with the others, or with `full` the unchanged lines of a file too. */
  load(path: string, full: boolean): void {
    if (this.loading().has(path)) {
      return;
    }
    this.loading.update((paths) => new Set(paths).add(path));
    const done = () => this.loading.update((paths) => new Set([...paths].filter((loading) => loading !== path)));
    this.mergeRequests.fileDiff(this.mergeRequestId(), path, full).subscribe({
      next: ([file]) => {
        done();
        if (file) {
          this.diffs.update((diffs) => diffs?.map((shown) => (shown.path === path ? file : shown)) ?? null);
        }
      },
      error: () => {
        done();
        this.toast.show(t('mergeRequests.fileDiffFailed'), 'error');
      },
    });
  }
}
