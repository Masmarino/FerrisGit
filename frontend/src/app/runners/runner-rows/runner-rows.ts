import { Component, computed, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Badge, BadgeVariant } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { ConfirmDangerModal } from '@masmarino/gabarit/confirm-danger-modal';
import { formatDateTime } from '@masmarino/gabarit/format';
import { Icon } from '@masmarino/gabarit/icon';
import { GbtInput } from '@masmarino/gabarit/input';
import { ListRow } from '@masmarino/gabarit/list-row';
import { Modal } from '@masmarino/gabarit/modal';
import { Tag } from '@masmarino/gabarit/tag';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { relativeWithOn } from '../../shared/i18n/dated';
import { activeLocale, t } from '../../shared/i18n/translator';
import { RunnerConnectivity, runnerConnectivity } from '../runner-connectivity';
import { InstanceRunner, RunnerScope, RunnersService, RunnerSummary } from '../runners.service';

const RELATIVE_OPTIONS = { style: 'short', maxUnit: 'day', absoluteAfterDays: 30 } as const;
const ABSOLUTE_OPTIONS = { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' } as const;

interface ConnectivityPresentation {
  label: string;
  variant: BadgeVariant;
  icon: string;
}

const CONNECTIVITY: Record<RunnerConnectivity, ConnectivityPresentation> = {
  online: { get label() { return t('runners.online'); }, variant: 'success', icon: 'circle-check' },
  offline: { get label() { return t('runners.offline'); }, variant: 'neutral', icon: 'circle-slash' },
  never: { get label() { return t('runners.never'); }, variant: 'neutral', icon: 'clock' },
};

interface RowDate {
  iso: string;
  label: string;
  title: string;
}

interface RunnerRow {
  runner: RunnerSummary;
  /** Whose runner it is, on the page that lists every scope. */
  scopeLabel: string | null;
  connectivity: RunnerConnectivity;
  presentation: ConnectivityPresentation;
  heartbeat: RowDate | null;
  created: RowDate;
}

function rowDate(iso: string, now: Date): RowDate {
  return { iso, label: relativeWithOn(iso, now, RELATIVE_OPTIONS), title: formatDateTime(iso, activeLocale(), ABSOLUTE_OPTIONS) };
}

function scopeLabel(runner: RunnerSummary | InstanceRunner): string | null {
  if (!('scope' in runner)) {
    return null;
  }
  const { kind, path } = runner.scope;
  return kind === 'instance' ? t('runners.scope.instance') : t(`runners.scope.${kind}`, { path: path ?? '—' });
}

/** Runners as rows, each renamed or revoked from its own. "En ligne" is derived when the list loads. */
@Component({
  selector: 'fg-runner-rows',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Badge, Button, ConfirmDangerModal, GbtInput, Icon, ListRow, Modal, Tag],
  templateUrl: './runner-rows.html',
  styleUrl: './runner-rows.scss',
})
export class RunnerRows {
  runners = input.required<(RunnerSummary | InstanceRunner)[]>();
  scope = input.required<RunnerScope>();
  /** A runner was renamed or revoked: the list is to be read again. */
  changed = output<void>();

  private service = inject(RunnersService);
  private toast = inject(GbtToastService);

  protected rows = computed<RunnerRow[]>(() => {
    const now = new Date();
    return this.runners().map((runner) => {
      const connectivity = runnerConnectivity(runner.lastHeartbeatAt, now);
      return {
        runner,
        scopeLabel: scopeLabel(runner),
        connectivity,
        presentation: CONNECTIVITY[connectivity],
        heartbeat: runner.lastHeartbeatAt ? rowDate(runner.lastHeartbeatAt, now) : null,
        created: rowDate(runner.createdAt, now),
      };
    });
  });

  protected renaming = signal<RunnerSummary | null>(null);
  protected newName = signal('');
  protected nameError = signal<string | null>(null);
  protected pendingRevoke = signal<RunnerSummary | null>(null);
  protected busy = signal(false);

  protected askRename(runner: RunnerSummary): void {
    this.newName.set(runner.name);
    this.nameError.set(null);
    this.renaming.set(runner);
  }

  protected rename(runner: RunnerSummary): void {
    if (this.busy()) {
      return;
    }
    const name = this.newName().trim();
    if (!name) {
      this.nameError.set(t('runners.nameRequired'));
      return;
    }
    this.busy.set(true);
    this.service.rename(this.scope(), runner.id, name).subscribe({
      next: () => {
        this.busy.set(false);
        this.renaming.set(null);
        this.toast.show(t('runners.renamed'));
        this.changed.emit();
      },
      error: () => {
        this.busy.set(false);
        this.nameError.set(t('runners.renameFailed'));
      },
    });
  }

  protected revoke(runner: RunnerSummary): void {
    if (this.busy()) {
      return;
    }
    this.busy.set(true);
    this.service.revoke(this.scope(), runner.id).subscribe({
      next: () => {
        this.busy.set(false);
        this.pendingRevoke.set(null);
        this.toast.show(t('runners.revoked'));
        this.changed.emit();
      },
      error: () => {
        this.busy.set(false);
        this.pendingRevoke.set(null);
        this.toast.show(t('runners.revokeFailed'), 'error');
      },
    });
  }
}
