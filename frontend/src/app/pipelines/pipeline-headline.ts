import { t, tn } from '../shared/i18n/translator';
import { TestResults } from './junit';
import { PipelineDetail } from './pipelines.service';

/** What became of a pipeline, in a sentence. `results` are those of its test reports, once read. */
export function pipelineHeadline(pipeline: PipelineDetail, results: TestResults | null): string {
  if (pipeline.error) {
    return t('pipelines.invalidFile');
  }
  switch (pipeline.status) {
    case 'success':
      return t('pipelines.headline.success');
    case 'canceled':
      return t('pipelines.headline.canceled');
    case 'pending':
      return t('pipelines.headline.pending');
    case 'running': {
      const running = pipeline.jobs.filter((job) => job.status === 'running');
      return running.length === 0 ? t('pipelines.headline.pending') : tn('pipelines.headline.running', running.length, { name: running[0].name });
    }
    case 'failed': {
      if (results && results.failed.length > 0) {
        return tn('pipelines.headline.testsFailed', results.failed.length, { total: results.total });
      }
      const failed = pipeline.jobs.filter((job) => job.status === 'failed');
      return failed.length === 0 ? t('pipelines.headline.failed') : tn('pipelines.headline.jobsFailed', failed.length, { name: failed[0].name });
    }
  }
}
