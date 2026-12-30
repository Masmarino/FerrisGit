import { afterRenderEffect, Component, computed, DestroyRef, ElementRef, inject, input, output } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Card, CardHeader } from '@masmarino/gabarit/card';
import { Checkbox } from '@masmarino/gabarit/checkbox';
import { Icon } from '@masmarino/gabarit/icon';
import { KeyCap } from '@masmarino/gabarit/key-cap';
import { SegmentedControl, SegmentedControlOption } from '@masmarino/gabarit/segmented-control';
import { Skeleton } from '@masmarino/gabarit/skeleton';
import { NearViewport } from '../../shared/near-viewport';
import { t, tn } from '../../shared/i18n/translator';
import { FileDiffView } from '../file-diff-view/file-diff-view';
import { FileReview } from '../file-review';
import { DiffView } from '../review-files';
import { ReviewFile, ReviewFileList } from '../review-file-list/review-file-list';
import { ReviewStep, ReviewSteps } from '../review-steps/review-steps';

export interface InlineComment {
  filePath: string;
  lineNumber: number;
  endLine?: number;
  side: 'old' | 'new';
  body: string;
  suggestedContent?: string;
}

/** The changed files, one after the other, beside their list, with the state of the review always at hand. */
@Component({
  selector: 'fg-merge-request-changes',
  standalone: true,
  imports: [TranslocoPipe, Badge, Button, Card, CardHeader, Checkbox, Icon, KeyCap, SegmentedControl, Skeleton, FileDiffView, NearViewport, ReviewFileList, ReviewSteps],
  templateUrl: './merge-request-changes.html',
  styleUrl: './merge-request-changes.scss',
})
export class MergeRequestChanges {
  review = input.required<FileReview>();
  /** The files could not be loaded. */
  failed = input(false);
  /** The diff is long to build: only once the reader has come to it. */
  opened = input(false);
  /** The way to the merge, empty when there is none left. */
  steps = input<ReviewStep[]>([]);
  canWrite = input(false);

  commentAdded = output<InlineComment>();
  replyAdded = output<{ replyToId: string; body: string }>();
  resolveToggled = output<{ commentId: string; resolved: boolean }>();
  applySuggestionClicked = output<{ commentId: string }>();
  reviewed = output<'approved' | 'changes_requested'>();

  private host = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;

  protected entries = computed(() => this.review().entries());
  protected summary = computed(() => tn('mergeRequests.changedFiles', this.entries().length));
  protected reviewFiles = computed<ReviewFile[]>(() =>
    this.entries().map((entry) => ({
      path: entry.file.path,
      directory: entry.directory,
      name: entry.name,
      ...entry.lines,
      openDiscussions: entry.comments.filter((comment) => comment.replyToId === null && !comment.resolved).length,
      read: entry.read,
    })),
  );
  protected readonly diffViewOptions: SegmentedControlOption<DiffView>[] = [
    { value: 'unified', label: t('mergeRequests.reading.unified') },
    { value: 'split', label: t('mergeRequests.reading.split') },
  ];
  protected readonly skeletonLines = ['92%', '78%', '64%'];

  constructor() {
    this.watchFiles();
  }

  protected goToFile(path: string): void {
    this.review().picked.set(path);
    const file = [...this.host.querySelectorAll<HTMLElement>('.mr-diff__file')].find((article) => article.dataset['path'] === path);
    file?.scrollIntoView?.({ block: 'start' });
    file?.focus({ preventScroll: true });
  }

  /** J and K go from file to file, V marks the current one read. Never while typing. */
  onKey(event: KeyboardEvent): void {
    const typing = (event.target as HTMLElement).closest('input:not([type="checkbox"]), textarea, select, [contenteditable], [role="combobox"], [role="listbox"]');
    const current = this.review().current();
    if (typing || event.ctrlKey || event.metaKey || event.altKey || current === null) {
      return;
    }
    const entries = this.entries();
    const index = entries.findIndex((entry) => entry.file.path === current);
    const next = entries[index + 1]?.file.path;
    switch (event.key.toLowerCase()) {
      case 'j':
        if (next) this.goToFile(next);
        break;
      case 'k':
        if (index > 0) this.goToFile(entries[index - 1].file.path);
        break;
      case 'v': {
        const read = !entries[index].read;
        this.review().setRead(current, read);
        if (read && next) this.goToFile(next);
        break;
      }
      default:
        return;
    }
    event.preventDefault();
  }

  /** Follows the scroll: the current file is the one under the top of the page. */
  private watchFiles(): void {
    if (typeof IntersectionObserver === 'undefined') {
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        const path = entries.filter((entry) => entry.isIntersecting).map((entry) => (entry.target as HTMLElement).dataset['path'])[0];
        if (path) {
          this.review().picked.set(path);
        }
      },
      { rootMargin: '-25% 0px -74% 0px' },
    );
    afterRenderEffect((onCleanup) => {
      this.entries();
      if (this.opened()) {
        this.host.querySelectorAll('.mr-diff__file').forEach((file) => observer.observe(file));
      }
      onCleanup(() => observer.disconnect());
    });
    inject(DestroyRef).onDestroy(() => observer.disconnect());
  }
}
