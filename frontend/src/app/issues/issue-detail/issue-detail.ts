import { Component, computed, effect, inject, input, OnInit, signal, TemplateRef, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { Alert } from '@masmarino/gabarit/alert';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Button } from '@masmarino/gabarit/button';
import { Card, CardHeader } from '@masmarino/gabarit/card';
import { DescriptionList, DescriptionListEntry } from '@masmarino/gabarit/description-list';
import { formatDateTime, GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { Icon } from '@masmarino/gabarit/icon';
import { IconMarker } from '@masmarino/gabarit/icon-marker';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { Panel } from '@masmarino/gabarit/panel';
import { Select } from '@masmarino/gabarit/select';
import { Skeleton } from '@masmarino/gabarit/skeleton';
import { Textarea } from '@masmarino/gabarit/textarea';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { UserChip } from '@masmarino/gabarit/user-chip';
import { Issue, IssueComment, IssuesService, isClosed } from '../issues.service';
import { ChildIssues } from '../child-issues/child-issues';
import { IssueTypeBadge } from '../issue-types/issue-type-badge/issue-type-badge';
import { childLevelOf, IssueField, IssueFieldValue, IssueType, IssueTypesService, parentLevelOf } from '../issue-types/issue-types.service';
import { IssueFormModal } from '../issue-form-modal/issue-form-modal';
import { labelSelectOptions, milestoneSelectOptions } from '../issue-filters';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { Label, LabelsService } from '../../labels/labels.service';
import { Milestone, MilestonesService } from '../../milestones/milestones.service';
import { MeService } from '../../shell/me.service';
import { UserRef } from '../../shared/user-ref';
import { MarkdownView } from '../../shared/markdown-view/markdown-view';
import { StatusBadge } from '../../shared/layout/status-badge/status-badge';
import { PageTitleService } from '../../shell/page-title.service';
import { TranslocoPipe } from '@jsverse/transloco';
import { TranslocoCountPipe } from '../../shared/i18n/transloco-count.pipe';
import { activeLocale, t } from '../../shared/i18n/translator';
import { PersonHue } from '../../shared/person/person-hue';
import { LabelTag } from '../../labels/label-tag/label-tag';
import { Reactions } from '../../shared/reactions/reactions';
import { ReactionsStore } from '../../shared/reactions/reactions.store';
import { provideReferences } from '../../repositories/provide-references';

interface DiscussionCard {
  id: string;
  authorName: string;
  byIssueAuthor: boolean;
  verb: string;
  createdAt: string;
  body: string;
  description: boolean;
}

@Component({
  selector: 'fg-issue-detail',
  standalone: true,
  imports: [
    PersonHue,
    Reactions,
    TranslocoCountPipe,
    TranslocoPipe,
    FormsModule,
    RouterLink,
    Alert,
    Avatar,
    Button,
    Card,
    CardHeader,
    DescriptionList,
    ChildIssues,
    IssueTypeBadge,
    Icon,
    IconMarker,
    IssueFormModal,
    Select,
    Skeleton,
    LabelTag,
    Textarea,
    MarkdownView,
    GbtDateTimePipe,
    GbtRelativeTimePipe,
    PageLayout,
    PageHeader,
    Panel,
    StatusBadge,
    UserChip,
  ],
  providers: [ReactionsStore, provideReferences()],
  templateUrl: './issue-detail.html',
  styleUrl: './issue-detail.scss',
})
export class IssueDetail implements OnInit {
  repositoryId = input.required<string>();
  number = input.required<number>();

  private shellTitle = inject(PageTitleService);
  private issuesService = inject(IssuesService);
  private reactions = inject(ReactionsStore);
  private repositoryContext = inject(RepositoryContextService);
  private typesService = inject(IssueTypesService);
  private labelsService = inject(LabelsService);
  private milestonesService = inject(MilestonesService);
  private me = inject(MeService);
  private toast = inject(GbtToastService);

  protected issue = signal<Issue | null>(null);
  protected loadFailed = signal(false);
  protected comments = signal<IssueComment[]>([]);
  protected labels = signal<Label[]>([]);
  protected milestones = signal<Milestone[]>([]);
  protected role = computed(() => this.repositoryContext.current()?.role ?? null);
  protected canWrite = computed(() => this.role() === 'owner' || this.role() === 'contributor' || this.role() === 'maintainer');

  protected pageTitle = computed(() => {
    const issue = this.issue();
    return issue ? `#${issue.number} ${issue.title}` : '';
  });
  protected path = computed(() => this.repositoryContext.current()?.path ?? []);
  private parents = signal<Issue[]>([]);
  protected parentLevel = computed(() => {
    const issue = this.issue();
    return issue ? parentLevelOf(issue.type.level) : null;
  });
  /** The open ones, and the issue's own one even when closed. Only a sub-task can't do without. */
  protected parentOptions = computed(() => {
    const own = this.issue()?.parent ?? null;
    const open = this.parents().filter((issue) => issue.number !== own?.number);
    return [
      ...(this.parentLevel() === 'epic' ? [{ value: null, label: t('issues.noParent') }] : []),
      ...[...(own ? [own] : []), ...open].map(({ number, title }) => ({ value: number, label: `#${number} ${title}` })),
    ];
  });
  protected parentLink = computed(() => ['/repositories', ...this.path(), '-', 'issues', String(this.issue()?.parent?.number)]);

  private types = signal<IssueType[]>([]);
  private childLevel = computed(() => {
    const issue = this.issue();
    return issue ? childLevelOf(issue.type.level) : null;
  });
  protected canAddChild = computed(() => this.canWrite() && this.types().some((type) => type.enabled && type.level === this.childLevel()));
  /** An epic always shows them; on another issue, only when there are some or one can be added. */
  protected showsChildren = computed(() => this.childLevel() === 'standard' || (this.childLevel() !== null && (this.canAddChild() || this.issue()?.childProgress !== null)));

  /** The fields of its type that have a value, in the order of the type. */
  protected fields = computed(() => {
    const issue = this.issue();
    const type = this.types().find((known) => known.key === issue?.kind);
    return (type?.fields ?? []).filter((field) => issue?.fields[field.key] !== undefined).map((field) => ({ field, value: this.fieldText(field, issue!.fields[field.key]) }));
  });

  private createdTemplate = viewChild.required<TemplateRef<unknown>>('createdTemplate');
  private closedTemplate = viewChild.required<TemplateRef<unknown>>('closedTemplate');

  protected dateEntries = computed<DescriptionListEntry[]>(() => {
    const i = this.issue();
    if (!i) return [];
    const entries: DescriptionListEntry[] = [{ term: t('common.createdMasculine'), value: this.createdTemplate() }];
    if (i.closedAt) entries.push({ term: t('common.closedLabel'), value: this.closedTemplate() });
    return entries;
  });
  protected closed = computed(() => {
    const issue = this.issue();
    return issue ? isClosed(issue) : false;
  });

  protected cards = computed<DiscussionCard[]>(() => {
    const issue = this.issue();
    if (!issue) {
      return [];
    }
    const authorId = issue.author?.id ?? null;
    const description: DiscussionCard = {
      id: 'description',
      authorName: issue.author?.username ?? t('common.unknownUser'),
      byIssueAuthor: authorId !== null,
      verb: t('issues.openedVerb'),
      createdAt: issue.createdAt,
      body: issue.description.trim(),
      description: true,
    };
    return [
      description,
      ...this.comments().map((comment) => ({
        id: comment.id,
        authorName: comment.author?.username ?? t('common.unknownUser'),
        byIssueAuthor: authorId !== null && comment.author?.id === authorId,
        verb: t('issues.commentedVerb'),
        createdAt: comment.createdAt,
        body: comment.body,
        description: false,
      })),
    ];
  });

  protected editing = signal(false);
  protected draft = signal('');
  protected posting = signal(false);

  protected canAssignToMe = computed(() => this.canWrite() && this.me.id() !== '' && this.issue()?.assignee?.id !== this.me.id());

  // Stable reference: binding `labels.map(...)` in the template built a new array on every pass, so NgModel
  // re-applied the value and re-triggered detection forever.
  protected labelIds = computed(() => this.issue()?.labels.map((label) => label.id) ?? []);
  protected labelOptions = computed(() => labelSelectOptions(this.labels()));
  protected milestoneOptions = computed(() => milestoneSelectOptions(this.milestones(), t('issues.noMilestone')));
  protected milestoneTitle = computed(() => {
    const id = this.issue()?.milestoneId;
    return id ? (this.milestones().find((milestone) => milestone.id === id)?.title ?? null) : null;
  });

  protected participants = computed<UserRef[]>(() => {
    const issue = this.issue();
    if (!issue) {
      return [];
    }
    const byId = new Map<string, UserRef>();
    for (const user of [issue.author, issue.assignee, ...this.comments().map((comment) => comment.author)]) {
      if (user && !byId.has(user.id)) {
        byId.set(user.id, user);
      }
    }
    return [...byId.values()];
  });

  protected readonly skeletonLines = ['92%', '78%', '64%'];

  constructor() {
    effect(() => this.shellTitle.set(this.pageTitle()));
    effect((onCleanup) => {
      const level = this.parentLevel();
      const types = this.types().filter((type) => type.level === level);
      if (this.canWrite() && types.length > 0) {
        const request = this.issuesService.listOpenOf(this.repositoryId(), types).subscribe({
          next: (parents) => this.parents.set(parents),
          error: () => this.toast.show(t('issues.oneFailedToast'), 'error'),
        });
        onCleanup(() => request.unsubscribe());
      }
    });
  }

  ngOnInit(): void {
    this.load();
  }

  private load(): void {
    this.reactions.load(`/api/repositories/${this.repositoryId()}/issues/${this.number()}`);
    this.issuesService.detail(this.repositoryId(), this.number()).subscribe({
      next: (issue) => this.issue.set(issue),
      error: () => {
        this.loadFailed.set(true);
        this.toast.show(t('issues.oneFailedToast'), 'error');
      },
    });
    this.issuesService.listComments(this.repositoryId(), this.number()).subscribe({
      next: (comments) => this.comments.set(comments),
      error: () => this.toast.show(t('issues.oneFailedToast'), 'error'),
    });
    this.typesService.list({ kind: 'repository', id: this.repositoryId() }).subscribe({
      next: (types) => this.types.set(types),
      error: () => this.toast.show(t('issues.oneFailedToast'), 'error'),
    });
    this.labelsService.listForRepository(this.repositoryId()).subscribe({
      next: (labels) => this.labels.set(labels),
      error: () => this.toast.show(t('issues.oneFailedToast'), 'error'),
    });
    this.milestonesService.listForRepository(this.repositoryId()).subscribe({
      next: (milestones) => this.milestones.set(milestones),
      error: () => this.toast.show(t('issues.oneFailedToast'), 'error'),
    });
  }

  protected onEdited(issue: Issue): void {
    this.editing.set(false);
    this.issue.set(issue);
  }

  /** Its progress decides which types it can still take. */
  protected onChildAdded(): void {
    this.issuesService.detail(this.repositoryId(), this.number()).subscribe({ next: (issue) => this.issue.set(issue), error: () => undefined });
  }

  private fieldText(field: IssueField, value: IssueFieldValue): string {
    if (field.kind === 'checkbox') {
      return value ? t('issues.yes') : t('issues.no');
    }
    if (field.kind === 'date') {
      // At noon, the day is the same in every time zone.
      return formatDateTime(`${value}T12:00:00`, activeLocale(), { dateStyle: 'medium' });
    }
    return typeof value === 'number' ? value.toLocaleString(activeLocale()) : String(value);
  }

  protected onLabelsChange(labelIds: string[]): void {
    this.labelsService.setForIssue(this.repositoryId(), this.issue()!.number, labelIds).subscribe({
      next: (labels) => {
        this.issue.update((i) => (i ? { ...i, labels } : i));
        this.toast.show(t('issues.labelsUpdated'));
      },
      error: () => this.toast.show(t('issues.labelsFailed'), 'error'),
    });
  }

  protected onMilestoneChange(milestoneId: string | null): void {
    const issue = this.issue();
    if (!issue) {
      return;
    }
    this.issuesService.update(this.repositoryId(), issue.number, { title: issue.title, description: issue.description, kind: issue.kind, milestoneId }).subscribe({
      next: (updated) => {
        this.issue.set(updated);
        this.toast.show(t('issues.milestoneUpdated'));
      },
      error: () => this.toast.show(t('issues.milestoneFailed'), 'error'),
    });
  }

  protected onParentChange(parentNumber: number | null): void {
    this.issuesService.setParent(this.repositoryId(), this.number(), parentNumber).subscribe({
      next: (updated) => {
        this.issue.set(updated);
        this.toast.show(t('issues.parentUpdated'));
      },
      error: () => this.toast.show(t('issues.parentFailed'), 'error'),
    });
  }

  protected assignToMe(): void {
    const me = this.me.id();
    if (!me) {
      return;
    }
    this.issuesService.assign(this.repositoryId(), this.number(), me).subscribe({
      next: (updated) => {
        this.issue.set(updated);
        this.toast.show(t('issues.assigned'));
      },
      error: () => this.toast.show(t('issues.assignFailed'), 'error'),
    });
  }

  // The draft is kept until the POST succeeds, so a failed request doesn't lose what was typed.
  addComment(): void {
    const body = this.draft().trim();
    if (!body || this.posting()) {
      return;
    }
    this.posting.set(true);
    this.issuesService.addComment(this.repositoryId(), this.number(), body).subscribe({
      next: () => {
        this.posting.set(false);
        this.clearDraft();
        this.toast.show(t('issues.commentAdded'));
        this.issuesService.listComments(this.repositoryId(), this.number()).subscribe({
          next: (comments) => this.comments.set(comments),
          error: () => this.toast.show(t('issues.commentReloadFailed'), 'error'),
        });
      },
      error: () => {
        this.posting.set(false);
        this.toast.show(t('issues.commentFailed'), 'error');
      },
    });
  }

  private clearDraft(): void {
    this.draft.set('');
  }

  closeIssue(): void {
    this.issuesService.close(this.repositoryId(), this.number()).subscribe({
      next: (issue) => {
        this.issue.set(issue);
        this.toast.show(t('issues.closed'));
      },
      error: () => this.toast.show(t('issues.closeFailed'), 'error'),
    });
  }

  reopenIssue(): void {
    this.issuesService.reopen(this.repositoryId(), this.number()).subscribe({
      next: (issue) => {
        this.issue.set(issue);
        this.toast.show(t('issues.reopened'));
      },
      error: () => this.toast.show(t('issues.reopenFailed'), 'error'),
    });
  }
}
