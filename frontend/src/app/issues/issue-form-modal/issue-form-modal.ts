import { Component, computed, DestroyRef, inject, input, OnInit, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { Select } from '@masmarino/gabarit/select';
import { Textarea } from '@masmarino/gabarit/textarea';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { t } from '../../shared/i18n/translator';
import { MarkdownEditor } from '../../shared/markdown-editor/markdown-editor';
import { issueKindOptions } from '../issue-kind';
import { Issue, IssuesService } from '../issues.service';

/**
 * Creates an issue, or edits the one it is given. Its parent rebuilds it on every opening: closing drops the draft, a
 * failed request keeps the dialog open with it.
 */
@Component({
  selector: 'fg-issue-form-modal',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Button, GbtInput, MarkdownEditor, Modal, Select, Textarea],
  templateUrl: './issue-form-modal.html',
  styleUrl: './issue-form-modal.scss',
})
export class IssueFormModal implements OnInit {
  repositoryId = input.required<string>();
  /** The issue to edit, read once. Without it, the form creates one. */
  issue = input<Issue | null>(null);
  saved = output<Issue>();
  closed = output<void>();

  private issues = inject(IssuesService);
  private toast = inject(GbtToastService);

  protected title = signal('');
  protected description = signal('');
  protected kind = signal<Issue['kind']>('task');
  protected titleTouched = signal(false);
  protected saving = signal(false);

  /** The part of the screen the keyboard of a phone leaves visible, for the styles. `null` while there is no telling. */
  protected visibleArea = signal<{ height: string; top: string } | null>(null);

  protected kindOptions = computed(() => issueKindOptions(this.issue()?.kind));
  protected canSubmit = computed(() => this.title().trim() !== '' && !this.saving());
  protected titleError = computed(() => (this.titleTouched() && this.title().trim() === '' ? t('issues.titleRequired') : null));

  constructor() {
    const viewport = window.visualViewport;
    if (viewport) {
      // Zooming in shrinks it too, and must not shrink the dialog.
      const measure = () => this.visibleArea.set(viewport.scale > 1.01 ? null : { height: `${viewport.height}px`, top: `${viewport.offsetTop}px` });
      measure();
      viewport.addEventListener('resize', measure);
      viewport.addEventListener('scroll', measure);
      inject(DestroyRef).onDestroy(() => {
        viewport.removeEventListener('resize', measure);
        viewport.removeEventListener('scroll', measure);
      });
    }
  }

  ngOnInit(): void {
    const issue = this.issue();
    if (issue) {
      this.title.set(issue.title);
      this.description.set(issue.description);
      this.kind.set(issue.kind);
    }
  }

  protected submit(): void {
    if (!this.canSubmit()) {
      this.titleTouched.set(true);
      return;
    }
    const edited = this.issue();
    const request = edited
      ? this.issues.update(this.repositoryId(), edited.number, this.title(), this.description(), this.kind(), edited.milestoneId)
      : this.issues.create(this.repositoryId(), this.title(), this.description(), this.kind());
    this.saving.set(true);
    request.subscribe({
      next: (issue) => {
        this.saving.set(false);
        this.toast.show(t(edited ? 'issues.updated' : 'issues.created'));
        this.saved.emit(issue);
      },
      error: () => {
        this.saving.set(false);
        this.toast.show(t(edited ? 'issues.editFailed' : 'issues.createFailed'), 'error');
      },
    });
  }
}
