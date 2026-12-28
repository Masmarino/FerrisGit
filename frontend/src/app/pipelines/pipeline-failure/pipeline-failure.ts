import { Component, computed, input } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { failurePassage, logLines } from '../log-passage';
import { pipelineLink } from '../pipeline-helpers';
import { PipelineLog } from '../pipeline-log/pipeline-log';
import { JobSummary } from '../pipelines.service';

/** The part of a failed job's log that says why it failed. */
@Component({
  selector: 'fg-pipeline-failure',
  standalone: true,
  imports: [RouterLink, TranslocoPipe, PipelineLog],
  templateUrl: './pipeline-failure.html',
  styleUrl: './pipeline-failure.scss',
})
export class PipelineFailure {
  job = input.required<JobSummary>();
  path = input.required<string[]>();
  pipelineId = input.required<string>();

  protected link = computed(() => pipelineLink(this.path(), this.pipelineId(), 'jobs', this.job().id));
  protected log = computed(() => {
    const lines = logLines(this.job().logs);
    const { from, to, errors } = failurePassage(lines);
    return { lines: lines.slice(from, to), first: from + 1, last: to, total: lines.length, marked: errors.map((line) => line - from) };
  });
}
