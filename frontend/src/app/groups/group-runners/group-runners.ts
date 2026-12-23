import { Component, computed, inject, OnInit, signal } from '@angular/core';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { RunnerScope } from '../../runners/runners.service';
import { ScopedRunnersSection } from '../../runners/scoped-runners/scoped-runners';
import { t } from '../../shared/i18n/translator';
import { PageTitleService } from '../../shell/page-title.service';
import { GroupsService } from '../groups.service';

/** The group's runners, for its maintainers. The server refuses anyone else. */
@Component({
  selector: 'fg-group-runners',
  standalone: true,
  imports: [TranslocoPipe, RouterLink, Button, PageHeader, PageLayout, ScopedRunnersSection],
  templateUrl: './group-runners.html',
  styleUrl: './group-runners.scss',
})
export class GroupRunners implements OnInit {
  private groups = inject(GroupsService);
  private pageTitle = inject(PageTitleService);

  protected readonly scope: RunnerScope = { kind: 'group', id: inject(ActivatedRoute).snapshot.paramMap.get('id') ?? '' };
  /** `null` until it is known, and if it can't be: the page works without it. */
  protected path = signal<string | null>(null);
  protected backLink = computed(() => ['/repositories', ...(this.path()?.split('/') ?? [])]);

  ngOnInit(): void {
    this.pageTitle.set(t('groups.runners.title'));
    this.groups.listMember().subscribe({
      next: (memberships) => this.path.set(memberships.find((m) => m.id === (this.scope as { id: string }).id)?.path ?? null),
      error: () => this.path.set(null),
    });
  }
}
