import { afterNextRender, Component, computed, inject, Injector, OnInit, signal, viewChild } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { EmptyState } from '@masmarino/gabarit/empty-state';
import { Icon } from '@masmarino/gabarit/icon';
import { ListCard } from '@masmarino/gabarit/list-card';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { Panel } from '@masmarino/gabarit/panel';
import { SkeletonList } from '@masmarino/gabarit/skeleton-list';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { t } from '../../shared/i18n/translator';
import { SettingsService } from '../../settings/settings.service';
import { PageTitleService } from '../../shell/page-title.service';
import { ONLINE_THRESHOLD_MS, runnerConnectivity } from '../runner-connectivity';
import { RunnerRegisterModal } from '../runner-register-modal/runner-register-modal';
import { RunnerRows } from '../runner-rows/runner-rows';
import { RunnerToken } from '../runner-token/runner-token';
import { InstanceRunner, RegisteredRunner, RunnerScope, RunnersService } from '../runners.service';

/** The administrators' page: every runner, whatever its scope. It registers the instance's. The page doesn't poll. */
@Component({
  selector: 'fg-runners-list',
  standalone: true,
  imports: [TranslocoPipe, PageHeader, PageLayout, Panel, Alert, Badge, Button, EmptyState, Icon, ListCard, SkeletonList, RunnerRegisterModal, RunnerRows, RunnerToken],
  templateUrl: './runners-list.html',
  styleUrl: './runners-list.scss',
})
export class RunnersList implements OnInit {
  private runners = inject(RunnersService);
  private pageTitle = inject(PageTitleService);
  private toast = inject(GbtToastService);
  private injector = inject(Injector);
  private settings = inject(SettingsService);

  protected readonly scope: RunnerScope = { kind: 'instance' };
  protected list = signal<InstanceRunner[]>([]);
  protected loaded = signal(false);
  protected loadFailed = signal(false);
  protected readonly onlineThresholdMinutes = ONLINE_THRESHOLD_MS / 60_000;

  protected tagsHelp = computed(() => (this.settings.publicSettings()?.executionEngine === 'kubernetes-and-runners' ? 'runners.tagsHelpWithKubernetes' : 'runners.tagsHelp'));

  protected summary = computed(() => {
    const list = this.list();
    if (list.length === 0) {
      return null;
    }
    const online = list.filter((runner) => runnerConnectivity(runner.lastHeartbeatAt) === 'online').length;
    return `${list.length} ${list.length === 1 ? 'runner' : 'runners'} · ${online} en ligne`;
  });

  protected registerOpen = signal(false);
  protected revealed = signal<{ name: string; token: string } | null>(null);
  private tokenCard = viewChild(RunnerToken);

  ngOnInit(): void {
    this.pageTitle.set(t('nav.runners'));
    this.refresh();
  }

  refresh(): void {
    this.runners.list().subscribe({
      next: (list) => {
        this.list.set(list);
        this.loadFailed.set(false);
        this.loaded.set(true);
      },
      error: () => {
        this.loadFailed.set(true);
        this.loaded.set(true);
        this.toast.show(t('runners.loadFailedToast'), 'error');
      },
    });
  }

  protected retryLoad(): void {
    this.loaded.set(false);
    this.loadFailed.set(false);
    this.refresh();
  }

  protected openRegister(): void {
    this.registerOpen.set(true);
  }

  protected onRegistered(runner: RegisteredRunner): void {
    this.registerOpen.set(false);
    this.revealed.set({ name: runner.name, token: runner.token });
    this.refresh();
    // The dialog gives focus back to its opener, so move it on to the token, the next thing to do.
    afterNextRender(() => this.tokenCard()?.focus(), { injector: this.injector });
  }
}
