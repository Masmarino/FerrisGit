import { HttpErrorResponse } from '@angular/common/http';
import { Component, OnInit, computed, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { Switch } from '@masmarino/gabarit/switch';
import { MergeRequestsService } from '../../merge-requests/merge-requests.service';
import { PipelinesService, WorkflowFile, workflowLabel } from '../../pipelines/pipelines.service';
import { t } from '../../shared/i18n/translator';
import { PipelineSchedule, PipelineScheduleRequest, RepositorySettingsService } from '../repository-settings.service';
import { envNameProblem } from '../ci-variable-name';

interface VariableRow {
  key: string;
  value: string;
}

/** The time zone of this browser, which is most likely the one the schedule is thought in. */
export function browserTimezone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  } catch {
    return 'UTC';
  }
}

/**
 * Creates a schedule, or changes `schedule`. Saving makes the current user its owner, which the dialog says when someone
 * else owns it. A refusal leaves it open with the server's reason, which names the field.
 */
@Component({
  selector: 'fg-pipeline-schedule-form',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Modal, Alert, Button, GbtInput, Select, Switch],
  templateUrl: './pipeline-schedule-form.html',
  styleUrl: './pipeline-schedule-form.scss',
})
export class PipelineScheduleForm implements OnInit {
  repositoryId = input.required<string>();
  /** The schedule to change; `null` to create one. */
  schedule = input<PipelineSchedule | null>(null);
  /** The signed-in user, to say when saving takes the schedule over from someone else. */
  currentUsername = input<string | null>(null);

  close = output<void>();
  saved = output<PipelineSchedule>();

  private settings = inject(RepositorySettingsService);
  private branchSource = inject(MergeRequestsService);
  private pipelines = inject(PipelinesService);

  // Public so the spec can drive them.
  description = signal('');
  cron = signal('0 2 * * *');
  timezone = signal(browserTimezone());
  branch = signal('');
  branches = signal<string[]>([]);
  variables = signal<VariableRow[]>([]);
  /** The workflow it starts, `''` for the main pipeline file. */
  workflow = signal('');
  /** The branch's files that a schedule can start; empty while loading or when they can't be listed. */
  workflows = signal<WorkflowFile[]>([]);
  active = signal(true);
  error = signal<string | null>(null);
  saving = signal(false);

  protected branchOptions = computed<SelectOption<string>[]>(() => {
    const names = this.branches();
    // A branch deleted since keeps showing, so the dialog doesn't change it behind the user's back.
    const all = this.branch() && !names.includes(this.branch()) ? [this.branch(), ...names] : names;
    return all.map((name) => ({ value: name, label: name }));
  });
  protected workflowOptions = computed<SelectOption<string>[]>(() => {
    const options = this.workflows()
      .filter((file) => file.key !== null)
      .map((file) => ({ value: file.key!, label: workflowLabel(file) }));
    // One no longer on the branch keeps showing, so the dialog doesn't change it behind the user's back.
    if (this.workflow() && !options.some((option) => option.value === this.workflow())) {
      options.unshift({ value: this.workflow(), label: this.workflow() });
    }
    return [{ value: '', label: t('repositories.schedules.mainFile') }, ...options];
  });
  protected badNames = computed(() =>
    this.variables()
      .map((row) => row.key.trim())
      .filter((key) => key !== '' && envNameProblem(key) !== null),
  );
  protected takesOver = computed(() => {
    const owner = this.schedule()?.owner?.username;
    return this.schedule() !== null && owner !== this.currentUsername();
  });
  protected canSave = computed(
    () => !this.saving() && this.description().trim() !== '' && this.cron().trim() !== '' && this.timezone().trim() !== '' && this.branch() !== '' && this.badNames().length === 0,
  );

  ngOnInit(): void {
    const schedule = this.schedule();
    if (schedule) {
      this.description.set(schedule.description);
      this.cron.set(schedule.cron);
      this.timezone.set(schedule.timezone);
      this.branch.set(schedule.branch);
      this.workflow.set(schedule.workflow ?? '');
      this.variables.set(Object.entries(schedule.variables).map(([key, value]) => ({ key, value })));
      this.active.set(schedule.active);
    }
    this.branchSource.listBranches(this.repositoryId()).subscribe({
      next: (branches) => {
        this.branches.set(branches.map((branch) => branch.name));
        if (!this.branch()) {
          this.branch.set(branches.find((branch) => branch.isDefault)?.name ?? branches[0]?.name ?? '');
        }
        this.loadWorkflows();
      },
      error: () => this.error.set(t('repositories.schedules.branchesFailed')),
    });
  }

  chooseBranch(branch: string): void {
    this.branch.set(branch);
    this.loadWorkflows();
  }

  /** The workflows of the branch whose `on` lets a schedule start them. Without them, only the main file is offered. */
  private loadWorkflows(): void {
    const branch = this.branch();
    if (!branch) {
      return;
    }
    this.pipelines.workflows(this.repositoryId(), branch).subscribe({
      next: (list) => {
        if (branch === this.branch()) {
          this.workflows.set(list.workflows.filter((file) => file.error === null && file.on.includes('schedule')));
        }
      },
      error: () => this.workflows.set([]),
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
    if (!this.canSave()) {
      return;
    }
    const variables: Record<string, string> = {};
    for (const row of this.variables()) {
      if (row.key.trim() !== '') {
        variables[row.key.trim()] = row.value;
      }
    }
    const request: PipelineScheduleRequest = {
      description: this.description().trim(),
      cron: this.cron().trim(),
      timezone: this.timezone().trim(),
      branch: this.branch(),
      workflow: this.workflow() || null,
      variables,
      active: this.active(),
    };
    const existing = this.schedule();
    const call = existing ? this.settings.updatePipelineSchedule(this.repositoryId(), existing.id, request) : this.settings.createPipelineSchedule(this.repositoryId(), request);
    this.error.set(null);
    this.saving.set(true);
    call.subscribe({
      next: (schedule) => {
        this.saving.set(false);
        this.saved.emit(schedule);
      },
      error: (error: HttpErrorResponse) => {
        this.saving.set(false);
        this.error.set(refusal(error));
      },
    });
  }
}

/** The server's reason names the field and what is wrong with it; anything else gets a generic message. */
function refusal(error: HttpErrorResponse): string {
  const reason = (error.error as { error?: unknown } | null)?.error;
  if (error.status === 403) {
    return t('repositories.schedules.protected');
  }
  if ((error.status === 400 || error.status === 404) && typeof reason === 'string') {
    return reason;
  }
  return t('repositories.schedules.saveFailed');
}
