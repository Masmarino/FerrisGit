import { HttpErrorResponse } from '@angular/common/http';
import { Component, OnInit, computed, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { Switch } from '@masmarino/gabarit/switch';
import { t } from '../../shared/i18n/translator';
import { PushMirror, PushMirrorRequest, RepositorySettingsService } from '../repository-settings.service';

/** The patterns of a text field: separated by commas or spaces, without the empty ones. */
export function patternsOf(text: string): string[] {
  return text
    .split(/[\s,]+/)
    .map((pattern) => pattern.trim())
    .filter((pattern) => pattern !== '');
}

/**
 * Creates a push mirror, or changes `mirror`. Its password is never shown: left empty when editing, the stored one stays.
 * A refusal leaves the dialog open with the server's reason, which names the field.
 */
@Component({
  selector: 'fg-push-mirror-form',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Modal, Alert, Button, GbtInput, Switch],
  templateUrl: './push-mirror-form.html',
  styleUrl: './push-mirror-form.scss',
})
export class PushMirrorForm implements OnInit {
  repositoryId = input.required<string>();
  /** The mirror to change; `null` to create one. */
  mirror = input<PushMirror | null>(null);

  close = output<void>();
  saved = output<PushMirror>();

  private settings = inject(RepositorySettingsService);

  // Public so the spec can drive them.
  url = signal('');
  username = signal('');
  password = signal('');
  clearPassword = signal(false);
  branches = signal('main');
  tags = signal('');
  releasesOnly = signal(false);
  forcePush = signal(false);
  active = signal(true);
  error = signal<string | null>(null);
  saving = signal(false);

  protected hasPassword = computed(() => this.mirror()?.hasPassword ?? false);
  /** A new address needs the password again: the stored one only goes where it was given for. */
  protected needsPasswordAgain = computed(() => {
    const mirror = this.mirror();
    return mirror !== null && mirror.hasPassword && this.url().trim() !== mirror.url && this.password() === '' && !this.clearPassword();
  });
  protected canSave = computed(
    () =>
      !this.saving() &&
      this.url().trim() !== '' &&
      (patternsOf(this.branches()).length > 0 || patternsOf(this.tags()).length > 0) &&
      (!this.releasesOnly() || patternsOf(this.tags()).length > 0) &&
      !this.needsPasswordAgain(),
  );

  ngOnInit(): void {
    const mirror = this.mirror();
    if (mirror) {
      this.url.set(mirror.url);
      this.username.set(mirror.username ?? '');
      this.branches.set(mirror.branches.join(', '));
      this.tags.set(mirror.tags.join(', '));
      this.releasesOnly.set(mirror.releasesOnly);
      this.forcePush.set(mirror.forcePush);
      this.active.set(mirror.active);
    }
  }

  submit(): void {
    if (!this.canSave()) {
      return;
    }
    const request: PushMirrorRequest = {
      url: this.url().trim(),
      username: this.username().trim() || null,
      branches: patternsOf(this.branches()),
      tags: patternsOf(this.tags()),
      releasesOnly: this.releasesOnly(),
      forcePush: this.forcePush(),
      active: this.active(),
    };
    if (this.clearPassword()) {
      request.password = '';
    } else if (this.password() !== '') {
      request.password = this.password();
    }
    const existing = this.mirror();
    const call = existing ? this.settings.updatePushMirror(this.repositoryId(), existing.id, request) : this.settings.createPushMirror(this.repositoryId(), request);
    this.error.set(null);
    this.saving.set(true);
    call.subscribe({
      next: (mirror) => {
        this.saving.set(false);
        this.saved.emit(mirror);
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
  if ((error.status === 400 || error.status === 404) && typeof reason === 'string') {
    return reason;
  }
  return t('repositories.mirrors.saveFailed');
}
