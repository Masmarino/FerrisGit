import { Component, computed, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { t } from '../../shared/i18n/translator';
import { MeService } from '../../shell/me.service';
import { PasswordPromptService } from './password-prompt.service';

/** The dialog of `PasswordPromptService`, once for the whole application. */
@Component({
  selector: 'fg-password-prompt',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Button, GbtInput, Modal],
  templateUrl: './password-prompt.html',
  styleUrl: './password-prompt.scss',
})
export class PasswordPrompt {
  protected prompt = inject(PasswordPromptService);
  protected me = inject(MeService);

  protected password = signal('');
  private missing = signal(false);
  protected error = computed(() => {
    if (this.missing()) {
      return t('passwordPrompt.missing');
    }
    return this.prompt.failure() === 'wrong' ? t('account.wrongPassword') : null;
  });

  constructor() {
    // Never kept longer than the dialog.
    effect(() => {
      if (!this.prompt.isOpen()) {
        this.password.set('');
        this.missing.set(false);
      }
    });
  }

  protected type(password: string): void {
    this.password.set(password);
    this.missing.set(false);
    this.prompt.failure.set(null);
  }

  protected confirm(): void {
    if (!this.password()) {
      this.missing.set(true);
      return;
    }
    this.prompt.confirm(this.password());
  }

  protected cancel(): void {
    this.prompt.cancel();
  }
}
