import { HttpErrorResponse } from '@angular/common/http';
import { Component, computed, inject, input, OnInit, signal } from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Card } from '@masmarino/gabarit/card';
import { ConfirmDangerModal } from '@masmarino/gabarit/confirm-danger-modal';
import { EmptyState } from '@masmarino/gabarit/empty-state';
import { GbtDateTimePipe } from '@masmarino/gabarit/format';
import { Icon } from '@masmarino/gabarit/icon';
import { ListRow } from '@masmarino/gabarit/list-row';
import { SkeletonList } from '@masmarino/gabarit/skeleton-list';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { pipelineLink } from '../../pipelines/pipeline-helpers';
import { MeService } from '../../shell/me.service';
import { StatusBadge } from '../../shared/layout/status-badge/status-badge';
import { t } from '../../shared/i18n/translator';
import { RepositoryContextService } from '../repository-context.service';
import { PipelineSchedule, RepositorySettingsService } from '../repository-settings.service';
import { createSettingsList } from '../settings-list';
import { PipelineScheduleForm } from './pipeline-schedule-form';

/** The repository's schedules, in its settings: each starts a pipeline on a branch at the times of a cron expression. */
@Component({
  selector: 'fg-repository-pipeline-schedules',
  standalone: true,
  imports: [
    TranslocoPipe,
    RouterLink,
    Alert,
    Badge,
    Button,
    Card,
    ConfirmDangerModal,
    EmptyState,
    GbtDateTimePipe,
    Icon,
    ListRow,
    SkeletonList,
    StatusBadge,
    PipelineScheduleForm,
  ],
  templateUrl: './repository-pipeline-schedules.html',
  styleUrl: './repository-pipeline-schedules.scss',
})
export class RepositoryPipelineSchedules implements OnInit {
  repositoryId = input.required<string>();

  private settings = inject(RepositorySettingsService);
  private toast = inject(GbtToastService);
  private router = inject(Router);
  private context = inject(RepositoryContextService);
  protected me = inject(MeService);

  protected list = createSettingsList(() => this.settings.listPipelineSchedules(this.repositoryId()));
  /** The schedule being edited, `'new'` for the creation dialog, or `null` when no dialog is open. */
  protected editing = signal<PipelineSchedule | 'new' | null>(null);
  protected pendingDelete = signal<PipelineSchedule | null>(null);
  protected deleting = signal(false);
  /** The schedule whose pipeline is being started, so a second click sends nothing. */
  protected running = signal<string | null>(null);
  protected path = computed(() => this.context.current()?.path ?? []);

  ngOnInit(): void {
    this.list.refresh();
  }

  protected pipelineLink(id: string): string[] {
    return pipelineLink(this.path(), id);
  }

  protected editedSchedule(): PipelineSchedule | null {
    const editing = this.editing();
    return editing === 'new' ? null : editing;
  }

  protected onSaved(schedule: PipelineSchedule): void {
    const created = this.editing() === 'new';
    this.editing.set(null);
    this.list.refresh();
    this.toast.show(t(created ? 'repositories.schedules.created' : 'repositories.schedules.saved', { description: schedule.description }));
  }

  runNow(schedule: PipelineSchedule): void {
    if (this.running()) {
      return;
    }
    this.running.set(schedule.id);
    this.settings.runPipelineSchedule(this.repositoryId(), schedule.id).subscribe({
      next: (pipeline) => {
        this.running.set(null);
        this.toast.show(t('repositories.schedules.started'));
        void this.router.navigate(pipelineLink(this.path(), pipeline.id));
      },
      error: (error: HttpErrorResponse) => {
        this.running.set(null);
        this.list.refresh();
        const reason = (error.error as { error?: unknown } | null)?.error;
        const message = error.status === 400 || error.status === 404 ? (typeof reason === 'string' ? reason : null) : null;
        this.toast.show(error.status === 403 ? t('repositories.schedules.protected') : (message ?? t('repositories.schedules.runFailed')), 'error');
      },
    });
  }

  protected delete(schedule: PipelineSchedule): void {
    if (this.deleting()) {
      return;
    }
    this.deleting.set(true);
    this.settings.deletePipelineSchedule(this.repositoryId(), schedule.id).subscribe({
      next: () => {
        this.deleting.set(false);
        this.pendingDelete.set(null);
        this.list.refresh();
        this.toast.show(t('repositories.schedules.deleted'));
      },
      error: () => {
        this.deleting.set(false);
        this.pendingDelete.set(null);
        this.toast.show(t('repositories.schedules.deleteFailed'), 'error');
      },
    });
  }
}
