import { HttpErrorResponse } from '@angular/common/http';
import { Component, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { TagInput } from '@masmarino/gabarit/tag-input';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { t } from '../../shared/i18n/translator';
import { RegisteredRunner, RunnerScope, RunnersService } from '../runners.service';

/** Registers a runner in a scope. Its parent rebuilds it on every opening, so a closed dialog never keeps a draft. */
@Component({
  selector: 'fg-runner-register-modal',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Alert, Button, GbtInput, Modal, TagInput],
  templateUrl: './runner-register-modal.html',
  styleUrl: './runner-register-modal.scss',
})
export class RunnerRegisterModal {
  scope = input.required<RunnerScope>();
  registered = output<RegisteredRunner>();
  closed = output<void>();

  private runners = inject(RunnersService);
  private toast = inject(GbtToastService);

  protected name = signal('');
  protected tags = signal<string[]>([]);
  protected nameError = signal<string | null>(null);
  protected refusal = signal<string | null>(null);
  protected busy = signal(false);
  protected readonly removeTagLabel = (tag: string) => t('runners.removeTag', { tag });

  protected close(): void {
    this.closed.emit();
  }

  register(): void {
    if (this.busy()) {
      return;
    }
    const name = this.name().trim();
    if (!name) {
      this.nameError.set(t('runners.nameRequired'));
      return;
    }
    this.nameError.set(null);
    this.refusal.set(null);
    this.busy.set(true);
    this.runners.register(this.scope(), name, this.tags()).subscribe({
      next: (runner) => {
        this.busy.set(false);
        this.toast.show(t('runners.registeredToast'));
        this.registered.emit(runner);
      },
      error: (error: HttpErrorResponse) => {
        this.busy.set(false);
        // A 409 is a scope that already has all the runners it may.
        this.refusal.set(t(error.status === 409 ? 'runners.tooMany' : 'runners.registerFailed'));
        this.toast.show(t('runners.registerFailedToast'), 'error');
      },
    });
  }
}
