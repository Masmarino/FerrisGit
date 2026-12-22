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
import { Switch } from '@masmarino/gabarit/switch';
import { forkJoin } from 'rxjs';
import { MergeRequestsService } from '../../merge-requests/merge-requests.service';
import { ReleasesService } from '../../releases/releases.service';
import { t } from '../../shared/i18n/translator';
import { PipelineSummary, PipelinesService, WorkflowFile, WorkflowInput, workflowLabel } from '../pipelines.service';

type RefKind = 'branch' | 'tag';

interface VariableRow {
  key: string;
  value: string;
}

/** What the server accepts as a variable name, which it checks again. */
const VARIABLE_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** The select's value for the main pipeline file, which has no key. */
const MAIN_FILE = '';

/**
 * The "Lancer une pipeline" dialog: a branch or a tag, which of its pipeline files to run, and the inputs it declares, or
 * free variables for the jobs when it declares none. The parent renders it under `@if`, so each opening starts from the
 * default branch. A refusal leaves it open with the server's reason. A server that can't list the files gets the main
 * one, with variables, as before.
 */
@Component({
  selector: 'fg-run-pipeline-modal',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Modal, Alert, Button, GbtInput, SegmentedControl, Select, Switch],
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
  /** The files of the chosen ref; `null` while loading, or when the server can't list them. */
  workflows = signal<WorkflowFile[] | null>(null);
  /** The chosen file's key, `MAIN_FILE` for the main one. */
  workflowKey = signal(MAIN_FILE);
  inputs = signal<Record<string, string>>({});
  error = signal<string | null>(null);
  loading = signal(true);
  starting = signal(false);

  protected kindOptions = computed<SegmentedControlOption<RefKind>[]>(() => [
    { value: 'branch', label: t('pipelines.run.branch') },
    { value: 'tag', label: t('pipelines.run.tag') },
  ]);
  protected branchOptions = computed<SelectOption<string>[]>(() => this.branches().map((name) => ({ value: name, label: name })));
  protected tagOptions = computed<SelectOption<string>[]>(() => this.tags().map((name) => ({ value: name, label: name })));
  /** What can be started by hand on the chosen ref. */
  protected runnable = computed(() => this.workflows()?.filter((file) => file.error === null && file.on.includes('manual')) ?? null);
  protected selected = computed(() => this.runnable()?.find((file) => (file.key ?? MAIN_FILE) === this.workflowKey()) ?? null);
  protected workflowOptions = computed<SelectOption<string>[]>(() =>
    (this.runnable() ?? []).map((file) => ({
      value: file.key ?? MAIN_FILE,
      label: file.key === null ? t('pipelines.run.mainFile', { path: file.path }) : workflowLabel(file),
    })),
  );
  /** A choice is only worth showing when there is one to make, or the only file isn't the main one. */
  protected showWorkflows = computed(() => {
    const files = this.runnable() ?? [];
    return files.length > 1 || (files.length === 1 && files[0].key !== null);
  });
  protected inputEntries = computed(() => Object.entries(this.selected()?.inputs ?? {}).map(([name, input]) => ({ name, input })));
  protected missingInputs = computed(() => this.inputEntries().filter(({ name, input }) => input.required && (this.inputs()[name] ?? '') === '').map(({ name }) => name));
  protected badNames = computed(() => this.variables().filter((row) => row.key.trim() !== '' && !VARIABLE_NAME.test(row.key.trim())).map((row) => row.key.trim()));
  protected canStart = computed(
    () =>
      !this.loading() &&
      !this.starting() &&
      (this.kind() === 'branch' ? this.branch() : this.tag()) !== '' &&
      this.badNames().length === 0 &&
      this.runnable()?.length !== 0 &&
      this.missingInputs().length === 0,
  );
  private workflowRequest = 0;

  ngOnInit(): void {
    forkJoin({ branches: this.branchSource.listBranches(this.repositoryId()), tags: this.tagSource.listTags(this.repositoryId()) }).subscribe({
      next: ({ branches, tags }) => {
        this.branches.set(branches.map((branch) => branch.name));
        this.tags.set(tags.map((tag) => tag.name));
        this.branch.set(branches.find((branch) => branch.isDefault)?.name ?? branches[0]?.name ?? '');
        this.tag.set(tags[0]?.name ?? '');
        this.loading.set(false);
        this.loadWorkflows();
      },
      error: () => {
        this.loading.set(false);
        this.error.set(t('pipelines.run.refsFailed'));
      },
    });
  }

  chooseKind(kind: RefKind): void {
    this.kind.set(kind);
    this.loadWorkflows();
  }

  chooseBranch(branch: string): void {
    this.branch.set(branch);
    this.loadWorkflows();
  }

  chooseTag(tag: string): void {
    this.tag.set(tag);
    this.loadWorkflows();
  }

  chooseWorkflow(key: string): void {
    this.workflowKey.set(key);
    this.inputs.set(defaults(this.selected()));
  }

  setInput(name: string, value: string): void {
    this.inputs.update((values) => ({ ...values, [name]: value }));
  }

  protected choiceOptions(input: WorkflowInput): SelectOption<string>[] {
    return input.options.map((option) => ({ value: option, label: option }));
  }

  /** The files of the chosen ref. The choice and the inputs stay when the same file is there; the newest answer wins. */
  private loadWorkflows(): void {
    const ref = this.kind() === 'branch' ? this.branch() : this.tag();
    if (ref === '') {
      this.workflows.set(null);
      return;
    }
    const request = ++this.workflowRequest;
    this.pipelines.workflows(this.repositoryId(), ref).subscribe({
      next: (list) => {
        if (request !== this.workflowRequest) {
          return;
        }
        const previous = this.workflowKey();
        this.workflows.set(list.workflows);
        const runnable = this.runnable() ?? [];
        const kept = runnable.find((file) => (file.key ?? MAIN_FILE) === previous);
        const chosen = kept ?? runnable.find((file) => file.key === null) ?? runnable[0];
        this.workflowKey.set(chosen?.key ?? MAIN_FILE);
        if (!kept) {
          this.inputs.set(defaults(chosen ?? null));
        }
      },
      error: () => {
        if (request === this.workflowRequest) {
          this.workflows.set(null);
          this.workflowKey.set(MAIN_FILE);
        }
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
    if (this.inputEntries().length > 0) {
      for (const { name } of this.inputEntries()) {
        const value = this.inputs()[name] ?? '';
        if (value !== '') {
          variables[name] = value;
        }
      }
    } else {
      for (const row of this.variables()) {
        if (row.key.trim() !== '') {
          variables[row.key.trim()] = row.value;
        }
      }
    }
    const target = this.kind() === 'branch' ? { branch: this.branch() } : { tag: this.tag() };
    const workflow = this.workflowKey() === MAIN_FILE ? {} : { workflow: this.workflowKey() };
    this.error.set(null);
    this.starting.set(true);
    this.pipelines.run(this.repositoryId(), { ...target, ...workflow, variables }).subscribe({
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

/** What the inputs of `file` start as: their defaults, a boolean without one being false. */
function defaults(file: WorkflowFile | null): Record<string, string> {
  const values: Record<string, string> = {};
  for (const [name, input] of Object.entries(file?.inputs ?? {})) {
    const value = input.default ?? (input.type === 'boolean' ? 'false' : '');
    if (value !== '') {
      values[name] = value;
    }
  }
  return values;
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
