import { computed, inject, signal } from '@angular/core';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { RepositorySettingsService } from '../../repositories/repository-settings.service';
import { t } from '../../shared/i18n/translator';
import { updateJob } from './pipeline-builder-model';
import { PipelineDocument } from './pipeline-document';
import { missingSecrets, secretUsage, wantedSecretNames } from './pipeline-references';
import { SecretUse } from './pipeline-secrets';

/** The secrets of the repository a pipeline is written for, and what its jobs do with them. Created in an injection context. */
export class RepositorySecrets {
  private settings = inject(RepositorySettingsService);
  private toast = inject(GbtToastService);

  /**
   * The names of the repository's secrets, or `null` while unknown (not a maintainer, or not loaded yet). The server
   * never sends their values.
   */
  readonly names = signal<string[] | null>(null);

  /** The secrets the jobs read that the repository does not have, with the jobs that read them. */
  readonly missing = computed<SecretUse[]>(() => {
    const secrets = this.names();
    if (secrets === null) {
      return [];
    }
    const uses = new Map<string, string[]>();
    for (const job of this.doc.state().jobs) {
      for (const name of missingSecrets(job, wantedSecretNames(job), secrets)) {
        uses.set(name, [...(uses.get(name) ?? []), job.name]);
      }
    }
    return [...uses].map(([name, jobs]) => ({ name, jobs }));
  });
  readonly existing = computed<SecretUse[]>(() => {
    const secrets = this.names() ?? [];
    return [...secretUsage(this.doc.state().jobs, secrets)].map(([name, jobs]) => ({ name, jobs }));
  });

  constructor(
    private doc: PipelineDocument,
    private repositoryId: () => string,
  ) {}

  load(): void {
    this.settings.listCiVariables(this.repositoryId()).subscribe({
      next: (variables) => this.names.set(variables.map((variable) => variable.key)),
      error: () => this.names.set(null),
    });
  }

  /**
   * Moves a variable that holds a secret into the repository's encrypted secrets, and out of the file everyone can
   * read.
   */
  convert(jobName: string, index: number): void {
    const row = this.doc.state().jobs.find((job) => job.name === jobName)?.variables[index];
    if (!row || row.key.trim() === '' || row.value === '') {
      return;
    }
    const key = row.key.trim();
    this.settings.setCiVariable(this.repositoryId(), key, row.value, true).subscribe({
      next: () => {
        // Look the job up by name, not by position: its variables may have changed while the secret was being saved. It
        // is a step of its own, so that it is never undone together with the keystrokes before it.
        const job = this.doc.state().jobs.find((candidate) => candidate.name === jobName);
        if (job) {
          this.doc.change(updateJob(this.doc.state(), jobName, { variables: job.variables.filter((variable) => variable.key.trim() !== key) }), t('pipelines.editor.edits.toSecret', { name: key }));
        }
        this.load();
        this.toast.show(t('pipelines.editor.nowSecret', { name: key }));
      },
      error: () => this.toast.show(t('pipelines.editor.secretFailed'), 'error'),
    });
  }
}
