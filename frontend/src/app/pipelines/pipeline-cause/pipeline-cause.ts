import { Component, computed, input } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Avatar } from '@masmarino/gabarit/avatar';
import { personColor } from '../../repositories/branch-graph/person-color';
import { t } from '../../shared/i18n/translator';
import { TranslocoCountPipe } from '../../shared/i18n/transloco-count.pipe';
import { FailedTest } from '../junit';
import { FailureOrigin } from '../pipeline-past';
import { pipelineLink } from '../pipeline-helpers';

const MAX_TESTS = 5;

/** What failed and since when, from the reports of the tests and the pipelines before. */
@Component({
  selector: 'fg-pipeline-cause',
  standalone: true,
  imports: [RouterLink, TranslocoPipe, TranslocoCountPipe, Avatar],
  templateUrl: './pipeline-cause.html',
  styleUrl: './pipeline-cause.scss',
})
export class PipelineCause {
  origin = input<FailureOrigin | null>(null);
  tests = input<FailedTest[]>([]);
  defaultBranch = input<string | null>(null);
  path = input.required<string[]>();
  pipelineId = input.required<string>();

  protected readonly personColor = personColor;
  protected shownTests = computed(() => this.tests().slice(0, MAX_TESTS));
  protected hiddenTests = computed(() => this.tests().length - this.shownTests().length);
  protected explanation = computed(() => {
    const origin = this.origin();
    switch (origin?.kind) {
      case 'since':
        return t('pipelines.cause.since');
      case 'same-commit':
        return t('pipelines.cause.sameCommit');
      case 'branch':
        return t('pipelines.cause.branch', { branch: this.defaultBranch() });
      case 'default-too':
        return t('pipelines.cause.defaultToo', { branch: this.defaultBranch() });
      default:
        return '';
    }
  });
  /** The pipeline that failed first, unless it is the one on show. */
  protected firstLink = computed(() => {
    const first = this.origin()?.first;
    return first && first.id !== this.pipelineId() ? pipelineLink(this.path(), first.id) : null;
  });
}
