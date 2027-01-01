import { Component, computed, inject, OnInit, signal } from '@angular/core';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { IssueTypesSettings } from '../../issues/issue-types/issue-types-settings/issue-types-settings';
import { IssueTypeOwner } from '../../issues/issue-types/issue-types.service';
import { t } from '../../shared/i18n/translator';
import { PageTitleService } from '../../shell/page-title.service';
import { GroupsService } from '../groups.service';

/** The issue types a group gives to the repositories under it, for its maintainers. The server refuses anyone else. */
@Component({
  selector: 'fg-group-issue-types',
  standalone: true,
  imports: [TranslocoPipe, RouterLink, Button, PageHeader, PageLayout, IssueTypesSettings],
  templateUrl: './group-issue-types.html',
  styleUrl: './group-issue-types.scss',
})
export class GroupIssueTypes implements OnInit {
  private groups = inject(GroupsService);
  private pageTitle = inject(PageTitleService);

  protected readonly owner: IssueTypeOwner = { kind: 'group', id: inject(ActivatedRoute).snapshot.paramMap.get('id') ?? '' };
  /** `null` until it is known, and if it can't be: the page works without it. */
  protected path = signal<string | null>(null);
  protected backLink = computed(() => ['/repositories', ...(this.path()?.split('/') ?? [])]);

  ngOnInit(): void {
    this.pageTitle.set(t('issueTypes.title'));
    this.groups.listMember().subscribe({
      next: (memberships) => this.path.set(memberships.find((m) => m.id === this.owner.id)?.path ?? null),
      error: () => this.path.set(null),
    });
  }
}
