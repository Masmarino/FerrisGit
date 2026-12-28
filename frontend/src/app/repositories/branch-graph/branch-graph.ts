import { afterNextRender, Component, computed, DestroyRef, ElementRef, inject, input, OnInit, signal, viewChild } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Avatar } from '@masmarino/gabarit/avatar';
import { GbtDateTimePipe } from '@masmarino/gabarit/format';
import { DashboardService } from '../../home/dashboard.service';
import { MergeRequestsService, MergeRequestSummary } from '../../merge-requests/merge-requests.service';
import { TranslocoCountPipe } from '../../shared/i18n/transloco-count.pipe';
import { t, tn } from '../../shared/i18n/translator';
import { statusPresentation } from '../../shared/layout/status-badge/status-badge';
import { commitTitle } from '../commit-format';
import { READ_ONLY_REPOSITORY } from '../read-only-repository';
import { BranchGraph as BranchGraphData, BranchLane, RepositoriesService } from '../repositories.service';
import { repositoryLink } from '../repository-links';
import { layoutGraph, ROW_HEIGHT, TRUNK_Y } from './graph-layout';
import { personColor } from '../../shared/person/person-color';

const MAX_OPEN_LANES = 5;
const DEFAULT_WIDTH = 800;

interface LaneLabel {
  name: string;
  row: number;
  title: string;
  author: string;
  color: string;
  link: string[];
  status: string;
  /** `waiting` is for the reader to act on. */
  tone: 'waiting' | 'failed' | 'none';
}

/** The recent life of a repository: its default branch, what was merged into it, and the branches still open. */
@Component({
  selector: 'fg-branch-graph',
  standalone: true,
  imports: [RouterLink, TranslocoPipe, TranslocoCountPipe, Avatar, GbtDateTimePipe],
  templateUrl: './branch-graph.html',
  styleUrl: './branch-graph.scss',
})
export class BranchGraph implements OnInit {
  repositoryId = input.required<string>();
  path = input.required<string[]>();

  private repositories = inject(RepositoriesService);
  private mergeRequestsService = inject(MergeRequestsService);
  private dashboard = inject(DashboardService);
  private destroyRef = inject(DestroyRef);
  private readonly readOnly = inject(READ_ONLY_REPOSITORY);

  protected readonly rowHeight = ROW_HEIGHT;
  protected readonly trunkY = TRUNK_Y;
  protected readonly personColor = personColor;
  protected readonly commitTitle = commitTitle;

  private frame = viewChild.required<ElementRef<HTMLElement>>('frame');
  protected width = signal(DEFAULT_WIDTH);

  private graph = signal<BranchGraphData | null>(null);
  /** `null` until they are there, so that no branch changes its label in front of the reader. */
  private mergeRequests = signal<MergeRequestSummary[] | null>(null);
  private toReview = signal<ReadonlySet<string>>(new Set());

  private latestByBranch = computed(() => {
    const latest = new Map<string, MergeRequestSummary>();
    for (const mr of this.mergeRequests() ?? []) {
      const known = latest.get(mr.sourceBranch);
      if (!known || mr.status === 'open' || (known.status !== 'open' && mr.createdAt > known.createdAt)) {
        latest.set(mr.sourceBranch, mr);
      }
    }
    return latest;
  });

  /** Branches still being worked on: one squashed into the default branch keeps its own commits, but is over. */
  private openLanes = computed(() => {
    const requests = this.latestByBranch();
    const over = (lane: BranchLane) => (requests.get(lane.name ?? '')?.status ?? 'open') !== 'open';
    const lanes = (this.graph()?.branches ?? []).filter((lane) => lane.mergeSha === null && !over(lane));
    const requested = (lane: BranchLane) => (requests.has(lane.name ?? '') ? 0 : 1);
    return [...lanes].sort((a, b) => requested(a) - requested(b));
  });

  protected defaultBranch = computed(() => this.graph()?.defaultBranch ?? '');
  protected hiddenCount = computed(() => {
    const graph = this.graph();
    if (!graph) return 0;
    const over = graph.branches.filter((lane) => lane.mergeSha === null).length - this.openLanes().length;
    return Math.max(0, graph.openBranchCount - over - MAX_OPEN_LANES);
  });

  /** Nothing to draw for a history in one line. */
  protected layout = computed(() => {
    const graph = this.graph();
    if (!graph || this.mergeRequests() === null) {
      return null;
    }
    const layout = layoutGraph(graph, this.openLanes().slice(0, MAX_OPEN_LANES), this.width());
    return layout.rows > 0 ? layout : null;
  });

  protected labels = computed<LaneLabel[]>(() =>
    (this.layout()?.open ?? []).map(({ lane, row, author }) => {
      const name = lane.name ?? '';
      const mr = this.latestByBranch().get(name);
      const person = mr?.author?.username ?? author;
      const base = { name, row, author: person, color: personColor(author) };
      if (!mr) {
        return { ...base, title: name, link: repositoryLink(this.path(), 'tree', name), status: tn('repositories.graph.commits', lane.commits.length), tone: 'none' };
      }
      return { ...base, title: mr.title, link: ['/repositories', ...this.path(), '-', 'merge-requests', mr.id], ...this.requestStatus(mr) };
    }),
  );

  constructor() {
    afterNextRender(() => {
      if (typeof ResizeObserver === 'undefined') return;
      const observer = new ResizeObserver(([entry]) => {
        // Hidden on a phone, where the branches are only listed.
        if (entry.contentRect.width > 0) this.width.set(Math.round(entry.contentRect.width));
      });
      observer.observe(this.frame().nativeElement);
      this.destroyRef.onDestroy(() => observer.disconnect());
    });
  }

  ngOnInit(): void {
    this.repositories.branchGraph(this.repositoryId()).subscribe({
      next: (graph) => {
        this.graph.set(graph);
        if (this.readOnly || !graph?.branches.some((lane) => lane.mergeSha === null)) {
          this.mergeRequests.set([]);
        } else {
          this.loadMergeRequests();
        }
      },
      error: () => {}, // The page is whole without it.
    });
  }

  private loadMergeRequests(): void {
    this.mergeRequestsService.listForRepository(this.repositoryId()).subscribe({
      next: (requests) => {
        this.mergeRequests.set(requests);
        if (requests.some((mr) => mr.status === 'open')) {
          this.dashboard.get().subscribe({
            next: ({ mergeRequestsToReview }) => this.toReview.set(new Set(mergeRequestsToReview.map((mr) => mr.id))),
            error: () => {},
          });
        }
      },
      error: () => this.mergeRequests.set([]),
    });
  }

  private requestStatus(mr: MergeRequestSummary): Pick<LaneLabel, 'status' | 'tone'> {
    const pipeline = mr.pipeline?.status ?? 'success';
    const pipelineStatus = () => t('mergeRequests.steps.pipeline', { status: statusPresentation('pipeline', pipeline).label });
    if (pipeline === 'failed') {
      return { status: pipelineStatus(), tone: 'failed' };
    }
    if (this.toReview().has(mr.id)) {
      return { status: t('repositories.graph.toReview'), tone: 'waiting' };
    }
    if (pipeline !== 'success') {
      return { status: pipelineStatus(), tone: 'none' };
    }
    return { status: t('repositories.graph.openRequest'), tone: 'none' };
  }
}
