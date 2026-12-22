import { HttpErrorResponse } from '@angular/common/http';
import { Component, OnInit, computed, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { SegmentedControl, SegmentedControlOption } from '@masmarino/gabarit/segmented-control';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { forkJoin } from 'rxjs';
import { MergeRequestsService } from '../../merge-requests/merge-requests.service';
import { ReleasesService } from '../../releases/releases.service';
import { t } from '../../shared/i18n/translator';
import { PipelineSummary, PipelinesService } from '../pipelines.service';

type RefKind = 'branch' | 'tag';

interface VariableRow {
  key: string;
  value: string;
}

/** What the server accepts as a variable name, which it checks again. */
const VARIABLE_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

/**
 * The "Lancer une pipeline" dialog: a branch or a tag, and variables for the jobs. The parent renders it under `@if`, so
 * each opening starts from the default branch with no variable. A refusal leaves it open with the server's reason.
 */
@Component({
  selector: 'fg-run-pipeline-modal',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Modal, Alert, Button, GbtInput, SegmentedControl, Select],
  templateUrl: './run-pipeline-modal.html',
  styleUrl: './run-pipeline-modal.scss',
})
export class RunPipelineModal implements OnInit {
  repositoryId = input.required<string>();

  close = output<void>();
  started = output<PipelineSummary>();

  private pipelines = inject(PipelinesService);
  private branchSource = inject(MergeRequestsService);
  private tagSource = inject(ReleasesService);

  // Public so the spec can drive them.
  kind = signal<RefKind>('branch');
  branches = signal<string[]>([]);
  tags = signal<string[]>([]);
  branch = signal('');
  tag = signal('');
  variables = signal<VariableRow[]>([]);
  error = signal<string | null>(null);
  loading = signal(true);
  starting = signal(false);

  protected kindOptions = computed<SegmentedControlOption<RefKind>[]>(() => [
    { value: 'branch', label: t('pipelines.run.branch') },
    { value: 'tag', label: t('pipelines.run.tag') },
  ]);
  protected branchOptions = computed<SelectOption<string>[]>(() => this.branches().map((name) => ({ value: name, label: name })));
  protected tagOptions = computed<SelectOption<string>[]>(() => this.tags().map((name) => ({ value: name, label: name })));
  protected badNames = computed(() => this.variables().filter((row) => row.key.trim() !== '' && !VARIABLE_NAME.test(row.key.trim())).map((row) => row.key.trim()));
  protected canStart = computed(() => !this.loading() && !this.starting() && (this.kind() === 'branch' ? this.branch() : this.tag()) !== '' && this.badNames().length === 0);

  ngOnInit(): void {
    forkJoin({ branches: this.branchSource.listBranches(this.repositoryId()), tags: this.tagSource.listTags(this.repositoryId()) }).subscribe({
      next: ({ branches, tags }) => {
        this.branches.set(branches.map((branch) => branch.name));
        this.tags.set(tags.map((tag) => tag.name));
        this.branch.set(branches.find((branch) => branch.isDefault)?.name ?? branches[0]?.name ?? '');
        this.tag.set(tags[0]?.name ?? '');
        this.loading.set(false);
      },
      error: () => {
        this.loading.set(false);
        this.error.set(t('pipelines.run.refsFailed'));
      },
    });
  }

  addVariable(): void {
    this.variables.update((rows) => [...rows, { key: '', value: '' }]);
  }

  removeVariable(index: number): void {
    this.variables.update((rows) => rows.filter((_, position) => position !== index));
  }

  setVariable(index: number, change: Partial<VariableRow>): void {
    this.variables.update((rows) => rows.map((row, position) => (position === index ? { ...row, ...change } : row)));
  }

  submit(): void {
    if (!this.canStart()) {
      return;
    }
    const variables: Record<string, string> = {};
    for (const row of this.variables()) {
      if (row.key.trim() !== '') {
        variables[row.key.trim()] = row.value;
      }
    }
    const target = this.kind() === 'branch' ? { branch: this.branch() } : { tag: this.tag() };
    this.error.set(null);
    this.starting.set(true);
    this.pipelines.run(this.repositoryId(), { ...target, variables }).subscribe({
      next: (pipeline) => {
        this.starting.set(false);
        this.started.emit(pipeline);
      },
      error: (error: HttpErrorResponse) => {
        this.starting.set(false);
        this.error.set(refusal(error));
      },
    });
  }
}

/** The server says why in plain words for a refusal it understood; anything else gets a generic message. */
function refusal(error: HttpErrorResponse): string {
  const reason = (error.error as { error?: unknown } | null)?.error;
  if (error.status === 403) {
    return t('pipelines.run.protected');
  }
  if ((error.status === 400 || error.status === 404) && typeof reason === 'string') {
    return reason;
  }
  return t('pipelines.run.failed');
}
