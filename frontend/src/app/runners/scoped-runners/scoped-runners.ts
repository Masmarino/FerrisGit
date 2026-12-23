import { afterNextRender, Component, computed, inject, Injector, input, OnInit, signal, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Card } from '@masmarino/gabarit/card';
import { ConfirmDangerModal } from '@masmarino/gabarit/confirm-danger-modal';
import { EmptyState } from '@masmarino/gabarit/empty-state';
import { SkeletonList } from '@masmarino/gabarit/skeleton-list';
import { Switch } from '@masmarino/gabarit/switch';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { SettingsService } from '../../settings/settings.service';
import { t } from '../../shared/i18n/translator';
import { RunnerRegisterModal } from '../runner-register-modal/runner-register-modal';
import { RunnerRows } from '../runner-rows/runner-rows';
import { RunnerToken } from '../runner-token/runner-token';
import { RegisteredRunner, RunnerScope, ScopedRunners, RunnersService } from '../runners.service';

interface RevealedToken {
  heading: string;
  usage: string;
  token: string;
}

/** The runners of a group, a repository or the signed-in user, for whoever manages them. */
@Component({
  selector: 'fg-scoped-runners',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Alert, Badge, Button, Card, ConfirmDangerModal, EmptyState, SkeletonList, Switch, RunnerRegisterModal, RunnerRows, RunnerToken],
  templateUrl: './scoped-runners.html',
  styleUrl: './scoped-runners.scss',
})
export class ScopedRunnersSection implements OnInit {
  scope = input.required<RunnerScope>();

  private service = inject(RunnersService);
  private settings = inject(SettingsService);
  private toast = inject(GbtToastService);
  private injector = inject(Injector);

  protected data = signal<ScopedRunners | null>(null);
  protected failed = signal(false);
  protected registerOpen = signal(false);
  protected revealed = signal<RevealedToken | null>(null);
  protected pendingTokenAction = signal<'replace' | 'remove' | null>(null);
  protected savingToken = signal(false);
  protected savingOwnOnly = signal(false);
  private tokenCard = viewChild(RunnerToken);

  protected help = computed(() => t(`runners.scoped.help.${this.scope().kind}`));
  /** What to know when jobs go to the cluster: all of them, so that these runners get none, or those without tags. */
  protected engineNotice = computed(() => {
    switch (this.settings.publicSettings()?.executionEngine) {
      case 'kubernetes':
        return 'runners.scoped.kubernetes';
      case 'kubernetes-and-runners':
        return 'runners.onlyWithTags';
      default:
        return null;
    }
  });

  ngOnInit(): void {
    this.refresh();
  }

  refresh(): void {
    this.service.listIn(this.scope()).subscribe({
      next: (data) => {
        this.data.set(data);
        this.failed.set(false);
      },
      error: () => {
        // After a first load, the old list stays and the toast says so.
        this.failed.set(this.data() === null);
        this.toast.show(t('runners.loadFailedToast'), 'error');
      },
    });
  }

  protected retry(): void {
    this.failed.set(false);
    this.refresh();
  }

  private reveal(token: RevealedToken): void {
    this.revealed.set(token);
    afterNextRender(() => this.tokenCard()?.focus(), { injector: this.injector });
  }

  protected onRegistered(runner: RegisteredRunner): void {
    this.registerOpen.set(false);
    this.reveal({ heading: t('runners.tokenHeading', { name: runner.name }), usage: t('runners.tokenUsage'), token: runner.token });
    this.refresh();
  }

  /** Replacing a token asks first, since the old one stops registering machines. */
  protected askNewToken(): void {
    if (this.data()?.registrationTokenConfigured) {
      this.pendingTokenAction.set('replace');
    } else {
      this.newToken();
    }
  }

  protected confirmTokenAction(): void {
    if (this.pendingTokenAction() === 'remove') {
      this.removeToken();
    } else {
      this.newToken();
    }
  }

  private newToken(): void {
    if (this.savingToken()) {
      return;
    }
    this.savingToken.set(true);
    this.service.newRegistrationToken(this.scope()).subscribe({
      next: ({ token }) => {
        this.savingToken.set(false);
        this.pendingTokenAction.set(null);
        this.reveal({ heading: t('runners.registration.tokenHeading'), usage: t('runners.registration.usage'), token });
        this.refresh();
      },
      error: () => this.tokenFailed(),
    });
  }

  private removeToken(): void {
    if (this.savingToken()) {
      return;
    }
    this.savingToken.set(true);
    this.service.removeRegistrationToken(this.scope()).subscribe({
      next: () => {
        this.savingToken.set(false);
        this.pendingTokenAction.set(null);
        this.toast.show(t('runners.registration.removed'));
        this.refresh();
      },
      error: () => this.tokenFailed(),
    });
  }

  private tokenFailed(): void {
    this.savingToken.set(false);
    this.pendingTokenAction.set(null);
    this.toast.show(t('runners.registration.failed'), 'error');
  }

  protected setOwnRunnersOnly(ownRunnersOnly: boolean): void {
    const scope = this.scope();
    const before = this.data();
    if (scope.kind !== 'repository' || !before || this.savingOwnOnly()) {
      return;
    }
    this.savingOwnOnly.set(true);
    this.data.set({ ...before, ownRunnersOnly });
    this.service.setOwnRunnersOnly(scope.id, ownRunnersOnly).subscribe({
      next: () => {
        this.savingOwnOnly.set(false);
        this.toast.show(t('runners.ownOnly.saved'));
      },
      error: () => {
        this.savingOwnOnly.set(false);
        this.data.set({ ...(this.data() ?? before), ownRunnersOnly: before.ownRunnersOnly });
        this.toast.show(t('runners.ownOnly.failed'), 'error');
      },
    });
  }
}
