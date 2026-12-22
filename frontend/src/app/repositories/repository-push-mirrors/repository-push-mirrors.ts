import { HttpErrorResponse } from '@angular/common/http';
import { Component, inject, input, OnInit, signal } from '@angular/core';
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
import { t } from '../../shared/i18n/translator';
import { PushMirror, RepositorySettingsService } from '../repository-settings.service';
import { createSettingsList } from '../settings-list';
import { PushMirrorForm } from './push-mirror-form';

/** The repository's push mirrors, in its settings: each publishes some branches and tags to another Git server. */
@Component({
  selector: 'fg-repository-push-mirrors',
  standalone: true,
  imports: [TranslocoPipe, Alert, Badge, Button, Card, ConfirmDangerModal, EmptyState, GbtDateTimePipe, Icon, ListRow, SkeletonList, PushMirrorForm],
  templateUrl: './repository-push-mirrors.html',
  styleUrl: './repository-push-mirrors.scss',
})
export class RepositoryPushMirrors implements OnInit {
  repositoryId = input.required<string>();

  private settings = inject(RepositorySettingsService);
  private toast = inject(GbtToastService);

  protected list = createSettingsList(() => this.settings.listPushMirrors(this.repositoryId()));
  /** The mirror being edited, `'new'` for the creation dialog, or `null` when no dialog is open. */
  protected editing = signal<PushMirror | 'new' | null>(null);
  protected pendingDelete = signal<PushMirror | null>(null);
  protected deleting = signal(false);
  /** The mirror being pushed now, so a second click sends nothing. */
  protected syncing = signal<string | null>(null);

  ngOnInit(): void {
    this.list.refresh();
  }

  protected editedMirror(): PushMirror | null {
    const editing = this.editing();
    return editing === 'new' ? null : editing;
  }

  /** What a mirror publishes, for its row: its branch and tag patterns. */
  protected follows(mirror: PushMirror): string {
    return [...mirror.branches, ...mirror.tags.map((tag) => t('repositories.mirrors.tagPattern', { pattern: tag }))].join(', ');
  }

  protected onSaved(mirror: PushMirror): void {
    const created = this.editing() === 'new';
    this.editing.set(null);
    this.list.refresh();
    this.toast.show(t(created ? 'repositories.mirrors.created' : 'repositories.mirrors.saved', { url: mirror.url }));
  }

  sync(mirror: PushMirror): void {
    if (this.syncing()) {
      return;
    }
    this.syncing.set(mirror.id);
    this.settings.syncPushMirror(this.repositoryId(), mirror.id).subscribe({
      next: (synced) => {
        this.syncing.set(null);
        this.list.refresh();
        if (synced.lastError) {
          this.toast.show(t('repositories.mirrors.syncFailed'), 'error');
        } else {
          this.toast.show(t('repositories.mirrors.synced', { url: synced.url }));
        }
      },
      error: (error: HttpErrorResponse) => {
        this.syncing.set(null);
        this.list.refresh();
        const reason = (error.error as { error?: unknown } | null)?.error;
        const message = error.status === 400 && typeof reason === 'string' ? reason : t('repositories.mirrors.syncFailed');
        this.toast.show(message, 'error');
      },
    });
  }

  protected delete(mirror: PushMirror): void {
    if (this.deleting()) {
      return;
    }
    this.deleting.set(true);
    this.settings.deletePushMirror(this.repositoryId(), mirror.id).subscribe({
      next: () => {
        this.deleting.set(false);
        this.pendingDelete.set(null);
        this.list.refresh();
        this.toast.show(t('repositories.mirrors.deleted'));
      },
      error: () => {
        this.deleting.set(false);
        this.pendingDelete.set(null);
        this.toast.show(t('repositories.mirrors.deleteFailed'), 'error');
      },
    });
  }
}
