import { Component, computed, DestroyRef, effect, inject, input, OnInit, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { Textarea } from '@masmarino/gabarit/textarea';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { t } from '../../shared/i18n/translator';
import { MarkdownEditor } from '../../shared/markdown-editor/markdown-editor';
import { filledValues, IssueFieldsForm, missesRequired } from '../issue-fields-form/issue-fields-form';
import { issueTypeOptions, issueTypePresentation } from '../issue-kind';
import { childLevelOf, IssueFieldValues, IssueType, IssueTypesService, parentLevelOf } from '../issue-types/issue-types.service';
import { Issue, IssuesService } from '../issues.service';

/**
 * Creates an issue, or edits the one it is given. Its parent rebuilds it on every opening: closing drops the draft, a
 * failed request keeps the dialog open with it.
 */
@Component({
  selector: 'fg-issue-form-modal',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Button, GbtInput, IssueFieldsForm, MarkdownEditor, Modal, Select, Textarea],
  templateUrl: './issue-form-modal.html',
  styleUrl: './issue-form-modal.scss',
})
export class IssueFormModal implements OnInit {
  repositoryId = input.required<string>();
  /** The issue to edit, read once. Without it, the form creates one. */
  issue = input<Issue | null>(null);
  /** The issue the new one goes under: only the types one level below are offered. */
  parent = input<Issue | null>(null);
  saved = output<Issue>();
  closed = output<void>();

  private issues = inject(IssuesService);
  private typesService = inject(IssueTypesService);
  private toast = inject(GbtToastService);

  protected title = signal('');
  protected description = signal('');
  private types = signal<IssueType[]>([]);
  /** `null` while the types load. If they can't be, a new issue takes the default one. */
  protected kind = signal<string | null>(null);
  protected parentNumber = signal<number | null>(null);
  private parents = signal<Issue[]>([]);
  protected fieldValues = signal<IssueFieldValues>({});
  protected titleTouched = signal(false);
  protected saving = signal(false);

  /** The part of the screen the keyboard of a phone leaves visible, for the styles. `null` while there is no telling. */
  protected visibleArea = signal<{ height: string; top: string } | null>(null);

  /** The template the description was last filled with: until it is changed, another type replaces it. */
  private filledWith = '';
  /** The editor reads its text once: a new value makes a new editor. */
  protected editorVersion = signal(0);

  private type = computed(() => this.types().find((type) => type.key === this.kind()) ?? null);
  protected kindOptions = computed(() => {
    const parent = this.parent();
    const edited = this.issue();
    const level = parent ? childLevelOf(parent.type.level) : edited?.childProgress ? edited.type.level : null;
    const offered = this.types().filter((type) => (type.enabled || type.key === edited?.kind) && (!level || type.level === level));
    if (edited && !offered.some((type) => type.key === edited.kind)) {
      return [{ value: edited.kind, ...issueTypePresentation(edited.type) }, ...issueTypeOptions(offered)];
    }
    return issueTypeOptions(offered);
  });
  protected kindHint = computed(() => (this.issue()?.childProgress ? t('issues.typeKeepsLevel') : ''));
  protected fields = computed(() => this.type()?.fields ?? []);

  protected parentLevel = computed(() => {
    const type = this.type();
    return type && !this.parent() ? parentLevelOf(type.level) : null;
  });
  protected needsParent = computed(() => this.parentLevel() === 'standard');
  protected parentOptions = computed<SelectOption<number | null>[]>(() => {
    const edited = this.issue();
    const own = edited?.parent && edited.type.level === this.type()?.level ? edited.parent : null;
    const open = this.parents().filter((issue) => issue.number !== own?.number && issue.number !== edited?.number);
    return [...(this.needsParent() ? [] : [{ value: null, label: t('issues.noParent') }]), ...[...(own ? [own] : []), ...open].map(({ number, title }) => ({ value: number, label: `#${number} ${title}` }))];
  });

  protected canSubmit = computed(
    () => this.title().trim() !== '' && !(this.needsParent() && this.parentNumber() === null) && !missesRequired(this.fields(), this.fieldValues()) && !this.saving(),
  );
  protected titleError = computed(() => (this.titleTouched() && this.title().trim() === '' ? t('issues.titleRequired') : null));

  constructor() {
    effect((onCleanup) => {
      const level = this.parentLevel();
      const types = this.types().filter((type) => type.level === level);
      this.parents.set([]);
      if (types.length > 0) {
        const request = this.issues.listOpenOf(this.repositoryId(), types).subscribe({ next: (issues) => this.parents.set(issues), error: () => undefined });
        onCleanup(() => request.unsubscribe());
      }
    });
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
      this.parentNumber.set(issue.parent?.number ?? null);
      this.fieldValues.set(issue.fields);
    }
    this.typesService.list({ kind: 'repository', id: this.repositoryId() }).subscribe({
      next: (types) => {
        this.types.set(types);
        if (this.kind() === null) {
          const offered = this.kindOptions().map((option) => option.value);
          this.onKindChange(types.find((type) => type.isDefault && offered.includes(type.key))?.key ?? offered[0] ?? null);
        }
      },
      error: () => this.toast.show(t('issues.typesFailed'), 'error'),
    });
  }

  protected onKindChange(kind: string | null): void {
    const level = this.type()?.level;
    this.kind.set(kind);
    if (level && level !== this.type()?.level) {
      this.parentNumber.set(null);
    }
    this.fillFromTemplate();
  }

  /** Never over something written. */
  private fillFromTemplate(): void {
    const current = this.description();
    const template = this.type()?.template ?? '';
    if (this.issue() || (current.trim() !== '' && current !== this.filledWith) || current === template) {
      return;
    }
    this.filledWith = template;
    this.description.set(template);
    this.editorVersion.update((version) => version + 1);
  }

  protected submit(): void {
    if (!this.canSubmit()) {
      this.titleTouched.set(true);
      return;
    }
    const edited = this.issue();
    const changes = {
      title: this.title(),
      description: this.description(),
      // Nothing is known of them without the type: they stay.
      ...(this.type() ? { parentNumber: this.parent()?.number ?? this.parentNumber(), fields: filledValues(this.fields(), this.fieldValues()) } : {}),
    };
    const request = edited
      ? this.issues.update(this.repositoryId(), edited.number, { ...changes, kind: this.kind() ?? edited.kind, milestoneId: edited.milestoneId })
      : this.issues.create(this.repositoryId(), { ...changes, kind: this.kind() ?? undefined });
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
