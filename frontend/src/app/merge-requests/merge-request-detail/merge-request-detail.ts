import { Component, computed, effect, ElementRef, inject, input, linkedSignal, OnInit, signal, untracked, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { HttpErrorResponse } from '@angular/common/http';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { Observable } from 'rxjs';
import { BranchComparison, Comment, Mergeability, MergeMethod, MergeRequestSummary, MergeRequestsService, ReviewSummary, TimelineResponse } from '../merge-requests.service';
import { RepositorySettingsService } from '../../repositories/repository-settings.service';
import { PageTitleService } from '../../shell/page-title.service';
import { injectRepositoryPermissions } from '../../repositories/repository-role';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { pipelineLink } from '../../pipelines/pipeline-helpers';
import { MergeRequestTimeline } from '../merge-request-timeline/merge-request-timeline';
import { MrApprovalsPanel } from '../mr-approvals-panel/mr-approvals-panel';
import { Label, LabelsService } from '../../labels/labels.service';
import { Milestone, MilestonesService } from '../../milestones/milestones.service';
import { FileReview } from '../file-review';
import { MergeRequestChanges } from '../merge-request-changes/merge-request-changes';
import { conditionText, mergeSteps, missingChecks } from '../merge-steps';
import { MergeRequestCommits } from '../merge-request-commits/merge-request-commits';
import { phoneSteps } from '../phone-steps';
import { PipelinesService } from '../../pipelines/pipelines.service';
import { injectIsPhone } from '../../shared/layout/is-phone';
import { ReviewStep, ReviewSteps } from '../review-steps/review-steps';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Card } from '@masmarino/gabarit/card';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { Icon } from '@masmarino/gabarit/icon';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { Panel } from '@masmarino/gabarit/panel';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { Skeleton } from '@masmarino/gabarit/skeleton';
import { Tab, Tabs } from '@masmarino/gabarit/tabs';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { UserChip } from '@masmarino/gabarit/user-chip';
import { UserRef } from '../../shared/user-ref';
import { StatusBadge } from '../../shared/layout/status-badge/status-badge';
import { mergeRequestEnd, participants } from '../merge-request-presentation';
import { TranslocoPipe } from '@jsverse/transloco';
import { t, tn } from '../../shared/i18n/translator';
import { PersonHue } from '../../shared/person/person-hue';
import { LabelTag } from '../../labels/label-tag/label-tag';
import { ReactionsStore } from '../../shared/reactions/reactions.store';
import { provideReferences } from '../../repositories/provide-references';

const OVERVIEW_TAB = 0;
const CHANGES_TAB = 1;

/** The tabs as a phone opens them, one page each, in their order. */
const VIEWS = ['discussion', 'changes', 'commits'] as const;
type View = (typeof VIEWS)[number];

@Component({
  selector: 'fg-merge-request-detail',
  standalone: true,
  imports: [
    PersonHue,
    TranslocoPipe,
    FormsModule,
    ReviewSteps,
    MergeRequestChanges,
    MergeRequestCommits,
    Avatar,
    MergeRequestTimeline,
    MrApprovalsPanel,
    Alert,
    Badge,
    Button,
    Card,
    Icon,
    Select,
    Skeleton,
    Tab,
    Tabs,
    LabelTag,
    GbtDateTimePipe,
    GbtRelativeTimePipe,
    PageLayout,
    PageHeader,
    Panel,
    StatusBadge,
    UserChip,
    RouterLink,
  ],
  providers: [ReactionsStore, provideReferences()],
  templateUrl: './merge-request-detail.html',
  styleUrl: './merge-request-detail.scss',
})
export class MergeRequestDetail implements OnInit {
  repositoryId = input.required<string>();
  mergeRequestId = input.required<string>();

  private mergeRequests = inject(MergeRequestsService);
  private reactions = inject(ReactionsStore);
  private pageTitle = inject(PageTitleService);
  private permissions = injectRepositoryPermissions();
  private labelsService = inject(LabelsService);
  private milestonesService = inject(MilestonesService);
  private toast = inject(GbtToastService);
  private repositoryContext = inject(RepositoryContextService);
  private repositorySettings = inject(RepositorySettingsService);

  private host = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;

  private timelineView = viewChild(MergeRequestTimeline);
  private changesView = viewChild(MergeRequestChanges);

  protected phone = injectIsPhone();
  private params = toSignal(inject(ActivatedRoute).queryParamMap);
  /** What a phone has opened from the summary, `null` on the summary itself. */
  protected view = computed<View | null>(() => VIEWS.find((view) => view === this.params()?.get('view')) ?? null);
  protected onSummary = computed(() => this.phone() && this.view() === null);

  protected mergeRequest = signal<MergeRequestSummary | null>(null);
  protected comparison = signal<BranchComparison | null>(null);
  private jobCount = signal<number | null>(null);
  protected loadFailed = signal(false);
  protected diffFailed = signal(false);
  protected comments = signal<Comment[]>([]);
  protected files = new FileReview(() => this.mergeRequestId(), this.comments);
  protected timeline = signal<TimelineResponse>({ author: null, items: [] });
  protected mergeConflict = signal(false);
  protected reviewSummary = signal<ReviewSummary | null>(null);
  /** What the merge needs, condition by condition; `null` until loaded, or when it could not be. */
  protected mergeability = signal<Mergeability | null>(null);
  protected conditionRows = computed(() => (this.mergeability()?.conditions ?? []).map((condition) => ({ met: condition.met, text: conditionText(condition) })));
  protected mergeBlocked = computed(() => !!this.reviewSummary()?.blocked || this.mergeability()?.mergeable === false);
  protected canWrite = this.permissions.canWrite;
  /** The server only lets the owner and Maintainers merge, so a Contributor gets no button. */
  protected canMerge = this.permissions.canMaintain;
  /** Starts on the repository's default method once its settings load (only Maintainers, who merge, can read them). */
  protected mergeMethod = signal<MergeMethod>('merge');
  protected readonly mergeMethodOptions: SelectOption<MergeMethod>[] = [
    { value: 'merge', label: t('mergeRequests.method.merge') },
    { value: 'squash', label: t('mergeRequests.method.squash') },
    { value: 'rebase', label: t('mergeRequests.method.rebase') },
  ];
  protected labels = signal<Label[]>([]);
  protected milestones = signal<Milestone[]>([]);

  protected author = computed<UserRef | null>(() => this.mergeRequest()?.author ?? this.timeline().author ?? null);
  protected branchesTitle = computed(() => {
    const mr = this.mergeRequest();
    return mr ? t('mergeRequests.mergeOf', { source: mr.sourceBranch, target: mr.targetBranch }) : '';
  });
  protected ended = computed(() => {
    const mr = this.mergeRequest();
    return mr ? mergeRequestEnd(mr) : null;
  });
  protected commentCountLabel = computed(() => {
    const count = this.comments().length;
    return count === 0 ? null : tn('common.comments', count);
  });

  /** The page of the latest merge request pipeline, once the repository's path is known. */
  protected pipelineLink = computed(() => {
    const pipeline = this.mergeRequest()?.pipeline;
    const path = this.repositoryContext.current()?.path;
    return pipeline && path ? pipelineLink(path, pipeline.id) : null;
  });

  protected activeTab = linkedSignal(() => Math.max(OVERVIEW_TAB, VIEWS.findIndex((view) => view === this.view())));
  /** The diff is only built once its tab is opened, and stays then: gbt-tabs only hides the tabs that aren't active. */
  protected changesOpened = linkedSignal<number, boolean>({ source: this.activeTab, computation: (tab, previous) => previous?.value || tab === CHANGES_TAB });
  protected showAside = computed(() => this.activeTab() === OVERVIEW_TAB);

  private openDiscussions = computed(() => this.comments().filter((comment) => comment.replyToId === null && comment.lineNumber !== null && !comment.resolved).length);
  private missingChecks = computed(() => missingChecks(this.mergeability()));

  protected repositoryPath = computed(() => this.repositoryContext.current()?.path.join('/') ?? '');
  protected changedLineCount = computed(() => this.files.changedLineCount());
  protected phoneSteps = computed<ReviewStep[]>(() => {
    const mergeRequest = this.mergeRequest();
    return mergeRequest
      ? phoneSteps({
          mergeRequest,
          comparison: this.comparison(),
          jobCount: this.jobCount(),
          missingChecks: this.missingChecks(),
          review: this.reviewSummary(),
          mergeability: this.mergeability(),
          openDiscussions: this.openDiscussions(),
        })
      : [];
  });
  /** What a phone opens from the summary, with where the reader is in each. */
  protected ways = computed<{ view: View; name: string; detail: string }[]>(() => {
    const files = this.files.entries();
    const read = files.filter((file) => file.read).length;
    const messages = this.comments().length;
    const open = this.openDiscussions();
    const commits = this.comparison()?.commits.length;
    return [
      { view: 'changes', name: tn('mergeRequests.ways.files', files.length), detail: read > 0 ? tn('mergeRequests.ways.read', read) : '' },
      {
        view: 'discussion',
        name: t('mergeRequests.ways.discussion'),
        detail: [messages > 0 ? tn('mergeRequests.ways.messages', messages) : '', open > 0 ? tn('mergeRequests.ways.toResolve', open) : ''].filter(Boolean).join(', '),
      },
      ...(commits === undefined ? [] : [{ view: 'commits' as const, name: t('common.commits'), detail: String(commits) }]),
    ];
  });

  /** The way to the merge: its pipeline, the reviews, the discussions, then the merge itself. */
  protected steps = computed<ReviewStep[]>(() =>
    mergeSteps({
      pipeline: this.mergeRequest()?.pipeline ?? null,
      missingChecks: this.missingChecks(),
      review: this.reviewSummary(),
      mergeability: this.mergeability(),
      openDiscussions: this.openDiscussions(),
    }),
  );

  // Computed because `labels.map(...)` in the template made a new array on every pass, so NgModel kept
  // re-applying the value and change detection never settled.
  protected labelIds = computed(() => this.mergeRequest()?.labels.map((label) => label.id) ?? []);
  protected labelOptions = computed<SelectOption<string>[]>(() => this.labels().map((label) => ({ value: label.id, label: label.name, color: label.color })));
  protected milestoneOptions = computed<SelectOption<string | null>[]>(() => [
    { value: null, label: t('issues.noMilestone') },
    ...this.milestones().map((milestone) => ({ value: milestone.id, label: milestone.title })),
  ]);
  protected milestoneTitle = computed(() => {
    const id = this.mergeRequest()?.milestoneId;
    return id ? (this.milestones().find((milestone) => milestone.id === id)?.title ?? null) : null;
  });

  protected participants = computed(() => participants(this.author(), this.timeline().items, this.reviewSummary()));

  protected readonly skeletonLines = ['92%', '78%', '64%'];

  constructor() {
    this.countJobs();
    // Each view of a phone is a page of its own: it starts at its top.
    effect(() => {
      this.view();
      if (untracked(this.phone)) {
        this.host.ownerDocument.defaultView?.scrollTo(0, 0);
      }
    });
    let defaultLoaded = false;
    effect(() => {
      if (!this.canMerge() || defaultLoaded) {
        return;
      }
      defaultLoaded = true;
      untracked(() =>
        this.repositorySettings.get(this.repositoryId()).subscribe({
          next: (settings) => this.mergeMethod.set(settings.defaultMergeMethod),
          // The merge still works without it, with 'merge' preselected.
          error: () => {},
        }),
      );
    });
  }

  /** The number of jobs is only told on a phone, and comes with the whole pipeline. */
  private countJobs(): void {
    const pipelines = inject(PipelinesService);
    const pipelineId = computed(() => (this.phone() ? this.mergeRequest()?.pipeline?.id : undefined));
    effect(() => {
      const id = pipelineId();
      if (id) {
        untracked(() => pipelines.detail(id).subscribe({ next: (pipeline) => this.jobCount.set(pipeline.jobs.length), error: () => {} }));
      }
    });
  }

  /** The keys of the review only work from within the tabs, with the diff open. */
  protected onReviewKey(event: KeyboardEvent): void {
    if (this.activeTab() === CHANGES_TAB) {
      this.changesView()?.onKey(event);
    }
  }

  ngOnInit(): void {
    this.reactions.load(`/api/merge-requests/${this.mergeRequestId()}`);
    this.mergeRequests.detail(this.mergeRequestId()).subscribe({
      next: (mr) => {
        this.mergeRequest.set(mr);
        this.pageTitle.set(mr.title);
      },
      error: () => {
        this.loadFailed.set(true);
        this.toast.show(t('mergeRequests.loadFailedToast'), 'error');
      },
    });
    this.mergeRequests.diff(this.mergeRequestId()).subscribe({
      next: ({ files, sourceSha }) => {
        this.files.open(files);
        this.readSha = sourceSha;
      },
      error: () => {
        this.diffFailed.set(true);
        this.toast.show(t('mergeRequests.loadFailedToast'), 'error');
      },
    });
    // The page stands without them.
    this.mergeRequests.commits(this.mergeRequestId()).subscribe({ next: (comparison) => this.comparison.set(comparison), error: () => {} });
    this.reloadComments();
    this.reloadReviews();
    this.reloadTimeline();
    this.loadInto(this.labelsService.listForRepository(this.repositoryId()), this.labels);
    this.loadInto(this.milestonesService.listForRepository(this.repositoryId()), this.milestones);
  }

  private loadInto<T>(request: Observable<T>, target: { set(value: T): void }): void {
    request.subscribe({ next: (value) => target.set(value), error: () => this.toast.show(t('mergeRequests.loadFailedToast'), 'error') });
  }

  protected onLabelsChange(labelIds: string[]): void {
    this.labelsService.setForMergeRequest(this.mergeRequestId(), labelIds).subscribe({
      next: (labels) => {
        this.mergeRequest.update((mr) => (mr ? { ...mr, labels } : mr));
        this.reloadTimeline();
        this.toast.show(t('issues.labelsUpdated'));
      },
      error: () => this.toast.show(t('issues.labelsFailed'), 'error'),
    });
  }

  protected onMilestoneChange(milestoneId: string | null): void {
    const mergeRequest = this.mergeRequest();
    if (!mergeRequest) {
      return;
    }
    this.mergeRequests.update(this.mergeRequestId(), mergeRequest.title, mergeRequest.description, milestoneId).subscribe({
      next: (updated) => {
        this.mergeRequest.set(updated);
        this.reloadTimeline();
        this.toast.show(t('issues.milestoneUpdated'));
      },
      error: () => this.toast.show(t('issues.milestoneFailed'), 'error'),
    });
  }

  private reloadComments(): void {
    this.loadInto(this.mergeRequests.listComments(this.mergeRequestId()), this.comments);
  }

  private reloadTimeline(): void {
    this.loadInto(this.mergeRequests.timeline(this.mergeRequestId()), this.timeline);
  }

  // The timeline and the Modifications tab load separate payloads, so a change in one must refresh both.
  private reloadDiscussion(): void {
    this.reloadComments();
    this.reloadTimeline();
  }

  private reloadReviews(): void {
    this.loadInto(this.mergeRequests.listReviews(this.mergeRequestId()), this.reviewSummary);
    this.reloadMergeability();
  }

  /** Quietly: without it the merge button still works, and the server still refuses what is missing. */
  private reloadMergeability(): void {
    this.mergeRequests.mergeability(this.mergeRequestId()).subscribe({
      next: (mergeability) => this.mergeability.set(mergeability),
      error: () => this.mergeability.set(null),
    });
  }

  protected onTimelineComment(body: string): void {
    this.mergeRequests.addComment(this.mergeRequestId(), body).subscribe({
      next: () => {
        // Only now is the draft cleared, so a failed POST doesn't lose what was typed.
        this.timelineView()?.clearDraft();
        this.reloadDiscussion();
        this.toast.show(t('issues.commentAdded'));
      },
      error: () => this.toast.show(t('mergeRequests.commentAddFailed'), 'error'),
    });
  }

  protected onCommentAdded(event: { filePath: string; lineNumber: number; endLine?: number; side: 'old' | 'new'; body: string; suggestedContent?: string }): void {
    this.mergeRequests
      .addComment(this.mergeRequestId(), event.body, { filePath: event.filePath, lineNumber: event.lineNumber, endLine: event.endLine, side: event.side, suggestedContent: event.suggestedContent })
      .subscribe({
        next: () => {
          this.reloadDiscussion();
          this.toast.show(t('issues.commentAdded'));
        },
        error: () => this.toast.show(t('mergeRequests.commentFailed'), 'error'),
      });
  }

  protected onReplyAdded(event: { replyToId: string; body: string }): void {
    this.mergeRequests.addComment(this.mergeRequestId(), event.body, { replyToId: event.replyToId }).subscribe({
      next: () => {
        this.reloadDiscussion();
        this.toast.show(t('mergeRequests.replyAdded'));
      },
      error: () => this.toast.show(t('mergeRequests.commentFailed'), 'error'),
    });
  }

  protected onResolveToggled(event: { commentId: string; resolved: boolean }): void {
    const call = event.resolved ? this.mergeRequests.resolveComment(this.mergeRequestId(), event.commentId) : this.mergeRequests.unresolveComment(this.mergeRequestId(), event.commentId);
    call.subscribe({
      next: () => {
        this.reloadDiscussion();
        this.toast.show(event.resolved ? t('mergeRequests.resolved') : t('mergeRequests.unresolved'));
      },
      error: () => this.toast.show(t('mergeRequests.commentFailed'), 'error'),
    });
  }

  protected onApplySuggestionClicked(event: { commentId: string }): void {
    this.mergeRequests.applySuggestion(this.mergeRequestId(), event.commentId).subscribe({
      next: () => {
        this.reloadDiscussion();
        this.toast.show(t('mergeRequests.suggestionApplied'));
      },
      error: () => this.toast.show(t('mergeRequests.commentFailed'), 'error'),
    });
  }

  /** The commit of the source branch this page shows: only that one is approved or merged from here. */
  private readSha: string | null = null;

  protected submitReview(decision: 'approved' | 'changes_requested'): void {
    this.mergeRequests.submitReview(this.mergeRequestId(), decision, this.readSha).subscribe({
      next: () => {
        this.reloadReviews();
        this.reloadTimeline();
        this.toast.show(decision === 'approved' ? t('mergeRequests.reviewApproved') : t('mergeRequests.reviewChanges'));
      },
      error: (error: HttpErrorResponse) => this.toast.show(t(error.status === 409 ? 'mergeRequests.changedSince' : 'mergeRequests.reviewFailed'), 'error'),
    });
  }

  protected merge(): void {
    this.mergeConflict.set(false);
    this.mergeRequests.merge(this.mergeRequestId(), this.mergeMethod(), this.readSha).subscribe({
      next: (result) => {
        if (result.outcome === 'conflicting') {
          this.mergeConflict.set(true);
          return;
        }
        this.mergeability.set(null);
        this.mergeRequest.set(result);
        this.reloadTimeline();
        this.toast.show(t('mergeRequests.mergedToast'));
      },
      // A refused merge says why (approvals, a pipeline, a branch that can't be rebased): show it rather than a generic error.
      error: (error: HttpErrorResponse) => {
        this.reloadMergeability();
        if (error.status === 409) {
          this.toast.show(t('mergeRequests.changedSince'), 'error');
          return;
        }
        const reason = error.status === 400 && typeof error.error?.error === 'string' ? error.error.error : null;
        this.toast.show(reason ? t('mergeRequests.mergeRefused', { reason }) : t('mergeRequests.mergeError'), 'error');
      },
    });
  }

  protected close(): void {
    // Refetch instead of navigating away, so the status badge updates in place.
    this.mergeRequests.close(this.mergeRequestId()).subscribe({
      next: () => {
        this.mergeRequests.detail(this.mergeRequestId()).subscribe({ next: (mr) => this.mergeRequest.set(mr) });
        this.reloadTimeline();
        this.toast.show(t('mergeRequests.closedToast'));
      },
      error: () => this.toast.show(t('mergeRequests.closeFailed'), 'error'),
    });
  }
}
