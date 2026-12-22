import { ChangeDetectionStrategy, Component, input, output } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { GbtBytesPipe, GbtDateTimePipe } from '@masmarino/gabarit/format';
import { PipelineReport, ReportFormat } from '../pipelines.service';
import { activeLocale } from '../../shared/i18n/translator';

/** How each format reads in the list: what it is, by name and by what it holds. */
export const REPORT_FORMAT_LABELS: Record<ReportFormat, string> = {
  sarif: 'SARIF',
  lcov: 'LCOV',
  cobertura: 'Cobertura',
  cyclonedx: 'CycloneDX',
  junit: 'JUnit',
};

/** The reports the pipeline's jobs attached, each to download. Nothing at all when there are none. */
@Component({
  selector: 'fg-pipeline-reports',
  standalone: true,
  imports: [TranslocoPipe, Badge, Button, GbtBytesPipe, GbtDateTimePipe],
  templateUrl: './pipeline-reports.html',
  styleUrl: './pipeline-reports.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PipelineReports {
  reports = input.required<PipelineReport[]>();
  /** The report being downloaded, if any. */
  downloading = input<string | null>(null);
  downloadRequested = output<PipelineReport>();

  protected readonly locale = activeLocale;
  protected readonly labels = REPORT_FORMAT_LABELS;
}
