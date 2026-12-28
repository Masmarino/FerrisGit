import { NgTemplateOutlet } from '@angular/common';
import { Component, computed, inject, OnInit, signal } from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Button } from '@masmarino/gabarit/button';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { Icon } from '@masmarino/gabarit/icon';
import { Skeleton } from '@masmarino/gabarit/skeleton';
import { SkeletonList } from '@masmarino/gabarit/skeleton-list';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { IssuesService } from '../../issues/issues.service';
import { MergeRequestsService } from '../../merge-requests/merge-requests.service';
import { notificationLink, notificationQueryParams, notificationSentence } from '../../notifications/notification-display';
import { PipelinesService } from '../../pipelines/pipelines.service';
import { personColor } from '../../repositories/branch-graph/person-color';
import { TranslocoCountPipe } from '../../shared/i18n/transloco-count.pipe';
import { t, tn } from '../../shared/i18n/translator';
import { PageTitleService } from '../../shell/page-title.service';
import { DashboardProject, DashboardService } from '../dashboard.service';
import { HomeState } from '../home-state.service';
import { postponedTodos } from '../postponed';
import { awaited, changedLines, mayHoldMore, Todo } from '../todo';

const TODO_LIMIT = 8;
const AWAITED_LIMIT = 5;
const ACTIVITY_LIMIT = 6;

/** Days without a commit after which a repository reads as quiet. */
const QUIET_DAYS = 4;
const DAY = 24 * 60 * 60 * 1000;

interface ProjectRow {
  id: string;
  path: string;
  link: string[];
  days: boolean[];
  workedDays: number;
  busy: boolean;
  status: string;
}

function projectStatus(project: DashboardProject): string {
  if (project.openMergeRequests > 0) {
    return tn('home.projects.open', project.openMergeRequests);
  }
  if (!project.lastCommitAt) {
    return t('home.projects.empty');
  }
  const quietFor = Math.floor((Date.now() - Date.parse(project.lastCommitAt)) / DAY);
  return quietFor >= QUIET_DAYS ? tn('home.projects.quiet', quietFor) : t('home.projects.upToDate');
}

/** No line break inside « guillemets », or a narrow column leaves a lone "»". */
function keepGuillemetsAttached(sentence: string): string {
  return sentence.replaceAll('« ', '«\u00a0').replaceAll(' »', '\u00a0»');
}

@Component({
  selector: 'fg-home-page',
  standalone: true,
  imports: [NgTemplateOutlet, TranslocoPipe, TranslocoCountPipe, RouterLink, GbtDateTimePipe, GbtRelativeTimePipe, Alert, Avatar, Button, Icon, Skeleton, SkeletonList],
  templateUrl: './home-page.html',
  styleUrl: './home-page.scss',
})
export class HomePage implements OnInit {
  private state = inject(HomeState);
  private dashboard = inject(DashboardService);
  private mergeRequests = inject(MergeRequestsService);
  private pipelines = inject(PipelinesService);
  private issues = inject(IssuesService);
  private toast = inject(GbtToastService);
  private router = inject(Router);
  private pageTitle = inject(PageTitleService);
  private postponed = postponedTodos();

  protected readonly personColor = personColor;
  protected data = this.state.data;
  protected failed = this.state.failed;

  /** The key of the item whose action is on its way to the server. */
  protected acting = signal<string | null>(null);
  protected showAllTodos = signal(false);
  protected showAllAwaited = signal(false);

  protected todos = computed<Todo[]>(() => {
    const later = this.postponed.keys();
    const rank = (todo: Todo) => later.indexOf(todo.key);
    return [...this.state.todos()].sort((a, b) => rank(a) - rank(b));
  });
  protected first = computed(() => this.todos()[0] ?? null);
  protected next = computed(() => this.todos().slice(1, this.showAllTodos() ? undefined : TODO_LIMIT));
  protected hiddenTodos = computed(() => this.todos().length - 1 - this.next().length);

  protected heading = computed(() => {
    const data = this.data();
    const count = this.todos().length;
    if (count === 0) {
      return t('home.nothing');
    }
    return data && mayHoldMore(data) ? tn('home.waitingAtLeast', count) : tn('home.waiting', count);
  });
  protected subheading = computed(() => {
    const todos = this.todos();
    if (todos.length === 0) {
      return t('home.nothingHint');
    }
    const lines = todos.reduce((sum, todo) => sum + (todo.action === 'review' ? changedLines(todo.changes) : 0), 0);
    const quickest = todos.length > 1 && this.postponed.keys().length === 0 ? t('home.quickestFirst') : '';
    return [lines > 0 ? tn('home.linesToReview', lines) : '', quickest].filter(Boolean).join(' ');
  });

  private allAwaited = computed(() => {
    const data = this.data();
    return data ? awaited(data) : [];
  });
  protected awaited = computed(() => this.allAwaited().slice(0, this.showAllAwaited() ? undefined : AWAITED_LIMIT));
  protected hiddenAwaited = computed(() => this.allAwaited().length - this.awaited().length);

  private loadedProjects = signal<DashboardProject[]>([]);
  protected projects = computed<ProjectRow[]>(() =>
    this.loadedProjects().map((project) => ({
      id: project.repository.id,
      path: project.repository.path.join('/'),
      link: ['/repositories', ...project.repository.path],
      days: project.days,
      workedDays: project.days.filter(Boolean).length,
      busy: project.openMergeRequests > 0,
      status: projectStatus(project),
    })),
  );

  protected activity = computed(() =>
    (this.data()?.activity ?? []).slice(0, ACTIVITY_LIMIT).map((n) => ({
      id: n.id,
      person: n.actorUsername,
      sentence: keepGuillemetsAttached(notificationSentence(n)),
      link: notificationLink(n),
      queryParams: notificationQueryParams(n),
      read: n.read,
      createdAt: n.createdAt,
    })),
  );

  ngOnInit(): void {
    this.pageTitle.set(t('nav.home'));
    this.load();
  }

  protected load(): void {
    this.state.load();
    // The page stands without them.
    this.dashboard.projects().subscribe({ next: (projects) => this.loadedProjects.set(projects), error: () => {} });
  }

  protected actionLabel(todo: Todo): string {
    return todo.action === 'launch' ? t('home.actions.launch', { job: todo.job.name }) : t(`home.actions.${todo.action}`);
  }

  /** What an action does here; reviewing, fixing and going on with an issue only open the page. */
  protected act(todo: Todo): void {
    switch (todo.action) {
      case 'merge':
        this.merge(todo, todo.mergeRequest.id);
        break;
      case 'launch':
        this.launch(todo, todo.job.pipelineId, todo.job.id, todo.job.name);
        break;
      case 'start':
        this.acting.set(todo.key);
        // Someone who may not change its status still gets to the issue.
        this.issues.updateStatus(todo.issue.repository.id, todo.issue.number, 'in_progress').subscribe({ next: () => this.open(todo), error: () => this.open(todo) });
        break;
      default:
        this.open(todo);
    }
  }

  protected postpone(todo: Todo): void {
    this.postponed.add(todo.key);
  }

  private open(todo: Todo): void {
    this.acting.set(null);
    void this.router.navigate(todo.link);
  }

  private merge(todo: Todo, id: string): void {
    this.acting.set(todo.key);
    this.mergeRequests.merge(id).subscribe({
      next: (result) => {
        if (result.outcome === 'conflicting') {
          this.toast.show(t('home.mergeConflict'), 'error');
          this.open(todo);
          return;
        }
        this.done(t('mergeRequests.mergedToast'));
      },
      error: () => {
        this.toast.show(t('mergeRequests.mergeError'), 'error');
        this.open(todo);
      },
    });
  }

  private launch(todo: Todo, pipelineId: string, jobId: string, name: string): void {
    this.acting.set(todo.key);
    this.pipelines.play(pipelineId, jobId).subscribe({
      next: () => this.done(t('home.launched', { job: name })),
      error: () => {
        this.toast.show(t('home.launchFailed', { job: name }), 'error');
        this.acting.set(null);
      },
    });
  }

  private done(message: string): void {
    this.acting.set(null);
    this.toast.show(message);
    this.state.load();
  }
}
