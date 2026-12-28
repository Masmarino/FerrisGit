import { afterRenderEffect, Component, computed, DestroyRef, effect, ElementRef, inject, input, linkedSignal, OnInit, signal, untracked, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { HttpErrorResponse } from '@angular/common/http';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { Observable } from 'rxjs';
import { BranchComparison, Comment, FileDiff, MergeCondition, Mergeability, MergeMethod, MergeRequestSummary, MergeRequestsService, ReviewSummary, TimelineResponse } from '../merge-requests.service';
import { RepositorySettingsService } from '../../repositories/repository-settings.service';
import { statusPresentation } from '../../shared/layout/status-badge/status-badge';
import { PageTitleService } from '../../shell/page-title.service';
import { injectRepositoryPermissions } from '../../repositories/repository-role';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { pipelineLink } from '../../pipelines/pipeline-helpers';
import { NearViewport } from '../../shared/near-viewport';
import { FileDiffView } from '../file-diff-view/file-diff-view';
import { MergeRequestTimeline } from '../merge-request-timeline/merge-request-timeline';
import { MrApprovalsPanel } from '../mr-approvals-panel/mr-approvals-panel';
import { Label, LabelsService } from '../../labels/labels.service';
import { Milestone, MilestonesService } from '../../milestones/milestones.service';
import { changedLines, DiffView, fingerprint, inReadingOrder, LineCount, loadDiffView, loadReadFiles, ReadFiles, saveDiffView, saveReadFiles, unifiedRowCount } from '../review-files';
import { ReviewFile, ReviewFileList } from '../review-file-list/review-file-list';
import { MergeRequestCommits } from '../merge-request-commits/merge-request-commits';
import { phoneSteps } from '../phone-steps';
import { PipelinesService } from '../../pipelines/pipelines.service';
import { injectIsPhone } from '../../shared/layout/is-phone';
import { ReviewStep, ReviewSteps } from '../review-steps/review-steps';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge, BadgeVariant } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Card, CardHeader } from '@masmarino/gabarit/card';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { Checkbox } from '@masmarino/gabarit/checkbox';
import { Icon } from '@masmarino/gabarit/icon';
import { KeyCap } from '@masmarino/gabarit/key-cap';
import { SegmentedControl, SegmentedControlOption } from '@masmarino/gabarit/segmented-control';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { Panel } from '@masmarino/gabarit/panel';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { Skeleton } from '@masmarino/gabarit/skeleton';
import { Tab, Tabs } from '@masmarino/gabarit/tabs';
import { Tag } from '@masmarino/gabarit/tag';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { UserChip } from '@masmarino/gabarit/user-chip';
import { UserRef } from '../../shared/user-ref';
import { StatusBadge } from '../../shared/layout/status-badge/status-badge';
import { mergeRequestEnd } from '../merge-request-presentation';
import { reviewStatus } from '../review-status';
import { TranslocoPipe } from '@jsverse/transloco';
import { t, tn } from '../../shared/i18n/translator';
import { PersonHue } from '../../shared/person/person-hue';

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
};

interface DiffEntry {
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

const OVERVIEW_TAB = 0;
const CHANGES_TAB = 1;

/** The tabs as a phone opens them, one page each, in their order. */
const VIEWS = ['discussion', 'changes', 'commits'] as const;
type View = (typeof VIEWS)[number];

@Component({
  selector: 'fg-merge-request-detail',
  standalone: true,
  imports: [PersonHue, TranslocoPipe, 
    FormsModule,
    FileDiffView,
    ReviewFileList,
    ReviewSteps,
    MergeRequestCommits,
    Avatar,
    Checkbox,
    KeyCap,
    SegmentedControl,
    NearViewport,
    MergeRequestTimeline,
    MrApprovalsPanel,
    Alert,
    Badge,
    Button,
    Card,
    CardHeader,
    Icon,
    Select,
    Skeleton,
    Tab,
    Tabs,
    Tag,
    GbtDateTimePipe,
    GbtRelativeTimePipe,
    PageLayout,
    PageHeader,
    Panel,
    StatusBadge,
    UserChip,
    RouterLink,
  ],
  templateUrl: './merge-request-detail.html',
  styleUrl: './merge-request-detail.scss',
})
export class MergeRequestDetail implements OnInit {
  repositoryId = input.required<string>();
  mergeRequestId = input.required<string>();

  private mergeRequests = inject(MergeRequestsService);
  private pageTitle = inject(PageTitleService);
  private permissions = injectRepositoryPermissions();
  private labelsService = inject(LabelsService);
  private milestonesService = inject(MilestonesService);
  private toast = inject(GbtToastService);
  private repositoryContext = inject(RepositoryContextService);
  private repositorySettings = inject(RepositorySettingsService);

  private host = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;

  private timelineView = viewChild(MergeRequestTimeline);

  protected phone = injectIsPhone();
  private params = toSignal(inject(ActivatedRoute).queryParamMap);
  /** What a phone has opened from the summary, `null` on the summary itself. */
  protected view = computed<View | null>(() => VIEWS.find((view) => view === this.params()?.get('view')) ?? null);
  protected onSummary = computed(() => this.phone() && this.view() === null);

  protected mergeRequest = signal<MergeRequestSummary | null>(null);
  protected comparison = signal<BranchComparison | null>(null);
  private jobCount = signal<number | null>(null);
  protected loadFailed = signal(false);
  /** `null` until loaded. */
  protected diffs = signal<FileDiff[] | null>(null);
  protected diffFailed = signal(false);
  /** The files being fetched on their own, by path. */
  protected loadingFiles = signal<ReadonlySet<string>>(new Set());
  protected comments = signal<Comment[]>([]);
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

  protected review = computed(() => reviewStatus(this.reviewSummary()));

  /** Reading the comments again gives new objects: a file whose comments are the same keeps its array, and isn't drawn again. */
  private commentsByFile = linkedSignal<Comment[], Map<string, Comment[]>>({
    source: this.comments,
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

  protected diffView = signal<DiffView>(loadDiffView());
  protected readonly diffViewOptions: SegmentedControlOption<DiffView>[] = [
    { value: 'unified', label: t('mergeRequests.reading.unified') },
    { value: 'split', label: t('mergeRequests.reading.split') },
  ];

  /** What each file held when the page got it: asking for more of its lines doesn't make it another one to read. */
  private fingerprints = signal<ReadonlyMap<string, string>>(new Map());
  private readFiles = signal<ReadFiles>({});
  private pickedFile = signal<string | null>(null);
  /** The file on screen, or the first one still to read. */
  protected currentFile = computed(() => this.pickedFile() ?? (this.diffEntries().find((entry) => !entry.read) ?? this.diffEntries()[0])?.file.path ?? null);
  protected reviewFiles = computed<ReviewFile[]>(() =>
    this.diffEntries().map((entry) => ({
      path: entry.file.path,
      directory: entry.directory,
      name: entry.name,
      ...entry.lines,
      openDiscussions: entry.comments.filter((comment) => comment.replyToId === null && !comment.resolved).length,
      read: entry.read,
    })),
  );

  private openDiscussions = computed(() => this.comments().filter((comment) => comment.replyToId === null && comment.lineNumber !== null && !comment.resolved).length);
  private missingChecks = computed<ReviewStep[]>(() =>
    (this.mergeability()?.conditions ?? []).flatMap((condition) =>
      condition.kind === 'check' && !condition.met
        ? [{ state: condition.status === 'failed' || condition.status === 'canceled' ? ('failed' as const) : ('waiting' as const), text: conditionText(condition) }]
        : [],
    ),
  );

  protected repositoryPath = computed(() => this.repositoryContext.current()?.path.join('/') ?? '');
  protected changedLineCount = computed(() => {
    const entries = this.diffEntries();
    const sum = (of: keyof LineCount) => entries.reduce((total, entry) => total + entry.lines[of], 0);
    return entries.length === 0 ? null : { additions: sum('added'), deletions: sum('removed') };
  });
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
    const files = this.diffEntries();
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
  protected steps = computed<ReviewStep[]>(() => {
    const steps: ReviewStep[] = [];
    const pipeline = this.mergeRequest()?.pipeline;
    if (pipeline) {
      const failed = pipeline.status === 'failed' || pipeline.status === 'canceled';
      steps.push({ state: pipeline.status === 'success' ? 'done' : failed ? 'failed' : 'waiting', text: t('mergeRequests.steps.pipeline', { status: statusPresentation('pipeline', pipeline.status).label }) });
    }
    // The approvals have their own step just below.
    steps.push(...this.missingChecks());
    const review = this.review();
    if (review) {
      steps.push({ state: review.tone === 'warning' ? 'failed' : review.blocked ? 'waiting' : review.tone === 'success' ? 'done' : 'todo', text: review.text, review: true });
    }
    const open = this.openDiscussions();
    if (open > 0) {
      steps.push({ state: 'waiting', text: tn('mergeRequests.openDiscussions', open) });
    }
    if (this.mergeability()?.mergeable && !this.reviewSummary()?.blocked) {
      steps.push({ state: open > 0 ? 'todo' : 'waiting', text: t('mergeRequests.steps.ready') });
    }
    return steps;
  });

  protected diffEntries = computed<DiffEntry[]>(() => {
    const comments = this.commentsByFile();
    const read = this.readFiles();
    const fingerprints = this.fingerprints();
    const unified = this.diffView() === 'unified';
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
  protected diffSummary = computed(() => {
    const count = this.diffEntries().length;
    return tn('mergeRequests.changedFiles', count);
  });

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

  /** Everyone involved, once each: author, then commenters and reviewers in timeline order, then the remaining reviewers. Unresolvable users are skipped. */
  protected participants = computed<UserRef[]>(() => {
    const people: (UserRef | null)[] = [this.author()];
    for (const item of this.timeline().items) {
      if (item.type === 'comment') {
        people.push(item.author);
      } else if (item.type === 'thread') {
        people.push(item.root.author, ...item.replies.map((reply) => reply.author));
      } else if (item.type === 'event' && item.kind === 'review_submitted') {
        people.push(item.actor);
      }
    }
    for (const review of this.reviewSummary()?.reviews ?? []) {
      people.push({ id: review.userId, username: review.username });
    }
    const byId = new Map<string, UserRef>();
    for (const person of people) {
      if (person && !byId.has(person.id)) {
        byId.set(person.id, person);
      }
    }
    return [...byId.values()];
  });

  protected readonly skeletonLines = ['92%', '78%', '64%'];

  constructor() {
    this.watchFiles();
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

  protected setDiffView(view: DiffView): void {
    this.diffView.set(view);
    saveDiffView(view);
  }

  protected setRead(path: string, read: boolean): void {
    this.readFiles.update(({ [path]: _, ...others }) => (read ? { ...others, [path]: this.fingerprints().get(path)! } : others));
    saveReadFiles(this.mergeRequestId(), this.readFiles());
  }

  protected goToFile(path: string): void {
    this.pickedFile.set(path);
    const file = [...this.host.querySelectorAll<HTMLElement>('.mr-diff__file')].find((article) => article.dataset['path'] === path);
    file?.scrollIntoView?.({ block: 'start' });
    file?.focus({ preventScroll: true });
  }

  /** J and K go from file to file, V marks the current one read. Only from within the tabs, never while typing. */
  protected onReviewKey(event: KeyboardEvent): void {
    const typing = (event.target as HTMLElement).closest('input:not([type="checkbox"]), textarea, select, [contenteditable], [role="combobox"], [role="listbox"]');
    const current = this.currentFile();
    if (this.activeTab() !== CHANGES_TAB || typing || event.ctrlKey || event.metaKey || event.altKey || current === null) {
      return;
    }
    const entries = this.diffEntries();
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
        this.setRead(current, read);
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
          this.pickedFile.set(path);
        }
      },
      { rootMargin: '-25% 0px -74% 0px' },
    );
    afterRenderEffect((onCleanup) => {
      this.diffEntries();
      if (this.changesOpened()) {
        this.host.querySelectorAll('.mr-diff__file').forEach((file) => observer.observe(file));
      }
      onCleanup(() => observer.disconnect());
    });
    inject(DestroyRef).onDestroy(() => observer.disconnect());
  }

  ngOnInit(): void {
    this.readFiles.set(loadReadFiles(this.mergeRequestId()));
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
      next: (diffs) => {
        this.fingerprints.set(new Map(diffs.map((file) => [file.path, fingerprint(file)])));
        this.diffs.set(diffs);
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

  /** Shows a file that was too long to come with the others, or with `full` the unchanged lines of a file too. */
  protected loadFile(path: string, full: boolean): void {
    if (this.loadingFiles().has(path)) {
      return;
    }
    this.loadingFiles.update((paths) => new Set(paths).add(path));
    const done = () => this.loadingFiles.update((paths) => new Set([...paths].filter((loading) => loading !== path)));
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

  protected submitReview(decision: 'approved' | 'changes_requested'): void {
    this.mergeRequests.submitReview(this.mergeRequestId(), decision).subscribe({
      next: () => {
        this.reloadReviews();
        this.reloadTimeline();
        this.toast.show(decision === 'approved' ? t('mergeRequests.reviewApproved') : t('mergeRequests.reviewChanges'));
      },
      error: () => this.toast.show(t('mergeRequests.reviewFailed'), 'error'),
    });
  }

  protected merge(): void {
    this.mergeConflict.set(false);
    this.mergeRequests.merge(this.mergeRequestId(), this.mergeMethod()).subscribe({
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

/** A condition of the merge in the reader's language. */
export function conditionText(condition: MergeCondition): string {
  switch (condition.kind) {
    case 'approvals':
      return t('mergeRequests.conditions.approvals', { given: condition.given, required: condition.required });
    case 'noChangesRequested':
      return condition.met ? t('mergeRequests.conditions.noChangesRequested') : t('mergeRequests.conditions.changesRequestedBy', { users: condition.requestedBy.join(', ') });
    case 'check': {
      const status = condition.status === null ? t('mergeRequests.conditions.notRun') : condition.status === 'skipped' ? t('mergeRequests.conditions.skipped') : statusPresentation('pipeline', condition.status).label;
      return t('mergeRequests.conditions.check', { name: condition.name, status });
    }
  }
}
