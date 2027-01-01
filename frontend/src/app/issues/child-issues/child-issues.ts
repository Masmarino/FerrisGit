import { Component, computed, inject, input, OnInit, output, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Button } from '@masmarino/gabarit/button';
import { Icon } from '@masmarino/gabarit/icon';
import { Panel } from '@masmarino/gabarit/panel';
import { ProgressBar } from '@masmarino/gabarit/progress-bar';
import { PersonHue } from '../../shared/person/person-hue';
import { statusPresentation } from '../../shared/layout/status-badge/status-badge';
import { t } from '../../shared/i18n/translator';
import { IssueFormModal } from '../issue-form-modal/issue-form-modal';
import { issueTypePresentation } from '../issue-kind';
import { isClosed, Issue, IssuesService } from '../issues.service';

/** The issues directly under another one, with how many are closed: those of an epic, or the sub-tasks of an issue. */
@Component({
  selector: 'fg-child-issues',
  standalone: true,
  imports: [TranslocoPipe, RouterLink, Avatar, Button, Icon, IssueFormModal, Panel, PersonHue, ProgressBar],
  templateUrl: './child-issues.html',
  styleUrl: './child-issues.scss',
})
export class ChildIssues implements OnInit {
  repositoryId = input.required<string>();
  parent = input.required<Issue>();
  path = input.required<string[]>();
  canAdd = input(false);
  added = output<void>();

  private issuesService = inject(IssuesService);

  protected issues = signal<Issue[] | null>(null);
  protected failed = signal(false);
  protected adding = signal(false);

  protected isEpic = computed(() => this.parent().type.level === 'epic');
  protected heading = computed(() => (this.isEpic() ? t('issues.epicIssues') : t('issues.subtasks')));
  protected rows = computed(() =>
    (this.issues() ?? []).map((issue) => ({
      issue,
      link: ['/repositories', ...this.path(), '-', 'issues', String(issue.number)],
      status: statusPresentation('issue', issue.status),
      type: issueTypePresentation(issue.type),
      closed: isClosed(issue),
    })),
  );
  private closedCount = computed(() => this.rows().filter((row) => row.closed).length);
  protected share = computed(() => this.closedCount() / (this.rows().length || 1));
  protected progress = computed(() => t('issues.childProgress', { closed: this.closedCount(), total: this.rows().length }));

  ngOnInit(): void {
    this.load();
  }

  private load(): void {
    this.issuesService.list(this.repositoryId(), { parent: this.parent().number }).subscribe({
      next: (issues) => {
        this.issues.set(issues);
        this.failed.set(false);
      },
      error: () => this.failed.set(true),
    });
  }

  protected onAdded(): void {
    this.adding.set(false);
    this.load();
    this.added.emit();
  }
}
