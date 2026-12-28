import { Component, input } from '@angular/core';
import { Badge } from '@masmarino/gabarit/badge';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { ListCard } from '@masmarino/gabarit/list-card';
import { ListRow } from '@masmarino/gabarit/list-row';
import { UserChip } from '@masmarino/gabarit/user-chip';
import { TranslocoPipe } from '@jsverse/transloco';
import { commitTitle, shortSha } from '../../repositories/commit-format';
import { CommitInfo } from '../../repositories/repositories.service';
import { PersonHue } from '../../shared/person/person-hue';

/** The commits a merge request brings, newest first. */
@Component({
  selector: 'fg-merge-request-commits',
  standalone: true,
  imports: [PersonHue, TranslocoPipe, Badge, ListCard, ListRow, UserChip, GbtDateTimePipe, GbtRelativeTimePipe],
  template: `
    <gbt-list-card [ariaLabel]="'common.commits' | transloco" state="ready">
      <ul class="merge-request-commits">
        @for (commit of commits(); track commit.sha) {
          <li>
            <gbt-list-row>
              <span class="merge-request-commits__title" [title]="commit.message">{{ commitTitle(commit.message) }}</span>
              <span row-meta class="merge-request-commits__meta">
                <gbt-user-chip [name]="commit.authorName" />
                <time [attr.datetime]="commit.committedAt" [title]="commit.committedAt | gbtDateTime: { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' }">{{
                  commit.committedAt | gbtRelativeTime: { style: 'short', maxUnit: 'day', absoluteAfterDays: 30 }
                }}</time>
                <gbt-badge mono [fullText]="commit.sha">{{ shortSha(commit.sha) }}</gbt-badge>
              </span>
            </gbt-list-row>
          </li>
        }
      </ul>
    </gbt-list-card>
  `,
  styleUrl: './merge-request-commits.scss',
})
export class MergeRequestCommits {
  commits = input.required<CommitInfo[]>();

  protected readonly commitTitle = commitTitle;
  protected readonly shortSha = shortSha;
}
