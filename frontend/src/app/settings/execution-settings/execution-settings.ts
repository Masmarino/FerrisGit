import { Component, computed, inject, linkedSignal, signal } from '@angular/core';
import { Card } from '@masmarino/gabarit/card';
import { Icon } from '@masmarino/gabarit/icon';
import { GbtInput } from '@masmarino/gabarit/input';
import { SegmentedControl, SegmentedControlOption } from '@masmarino/gabarit/segmented-control';
import { Switch } from '@masmarino/gabarit/switch';
import { FormsModule } from '@angular/forms';
import { RunnerRegistrationToken } from '../runner-registration-token/runner-registration-token';
import { SettingsSaveBar } from '../settings-save-bar/settings-save-bar';
import { SettingsEditor } from '../settings-editor';
import { ExecutionEngine, SystemSettingsUpdate, usesRunners } from '../settings.service';
import { TranslocoPipe } from '@jsverse/transloco';
import { t } from '../../shared/i18n/translator';

const engineOptions = (): SegmentedControlOption<ExecutionEngine>[] => [
  { value: 'docker-runners', label: t('settings.execution.engineRunners') },
  { value: 'kubernetes', label: t('settings.execution.kubernetes') },
  { value: 'kubernetes-and-runners', label: t('settings.execution.engineBoth') },
];

const ENGINE_HINTS: Record<ExecutionEngine, string> = {
  'docker-runners': 'settings.execution.runnersHint',
  kubernetes: 'settings.execution.kubernetesHint',
  'kubernetes-and-runners': 'settings.execution.bothHint',
};

const configuredOrDetected = (configured: string | null, detected: string | null) => configured ?? detected ?? '';

/** Empty is "no limit" (`null`); otherwise a whole number, `min` or more, as the server requires. `undefined`: invalid. */
function parseCount(value: string, min = 1): number | null | undefined {
  const trimmed = value.trim();
  if (trimmed === '') {
    return null;
  }
  const count = Number(trimmed);
  return /^\d+$/.test(trimmed) && Number.isSafeInteger(count) && count >= min ? count : undefined;
}

const countText = (count: number | null) => String(count ?? '');

/** The server's bound for the size of an archive of artifacts, in MB. */
export const MAX_ARTIFACT_SIZE_MB = 10_240;

/** A whole number of MB, 1 to the server's bound. `undefined`: invalid. */
function parseArtifactSize(value: string): number | undefined {
  const count = parseCount(value);
  return count !== null && count !== undefined && count <= MAX_ARTIFACT_SIZE_MB ? count : undefined;
}

/**
 * The "Exécution" section: where jobs run, then the settings of that engine only (the runners', the cluster's, or both
 * when both work), Docker in jobs, log retention, the size of artifacts and the quotas of repositories. Nothing is saved until "Enregistrer", which sends what is shown in one
 * request; generating or removing the runners' registration token stays an action of its own.
 */
@Component({
  selector: 'fg-execution-settings',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Card, GbtInput, Icon, SegmentedControl, Switch, RunnerRegistrationToken, SettingsSaveBar],
  templateUrl: './execution-settings.html',
  styleUrl: './execution-settings.scss',
})
export class ExecutionSettings {
  private editor = inject(SettingsEditor);

  protected settings = this.editor.saved;
  protected readonly engineOptions = engineOptions();
  protected readonly maxArtifactSize = MAX_ARTIFACT_SIZE_MB;

  // Drafts: each follows the saved value until edited, and again after a save.
  protected engine = linkedSignal<ExecutionEngine>(() => this.settings().executionEngine);
  protected namespace = linkedSignal(() => this.namespaceDefault());
  protected storageClass = linkedSignal(() => this.storageClassDefault());
  protected maxJobs = linkedSignal(() => countText(this.settings().maxConcurrentJobs));
  protected retention = linkedSignal(() => countText(this.settings().logRetentionDays));
  protected artifactSize = linkedSignal(() => String(this.settings().maxArtifactSizeMb));
  protected repositorySize = linkedSignal(() => countText(this.settings().maxRepositorySizeMb));
  protected repositoriesPerUser = linkedSignal(() => countText(this.settings().maxRepositoriesPerUser));
  protected docker = linkedSignal(() => this.settings().dockerInJobs);
  /**
   * A Kubernetes field pre-filled from the cluster is only saved once edited: tabbing through it saves nothing. Saving
   * the detected StorageClass is how the admin confirms it supports ReadWriteMany.
   */
  private namespaceEdited = linkedSignal(() => (this.settings(), false));
  private storageClassEdited = linkedSignal(() => (this.settings(), false));
  protected tokenDraft = this.editor.runnerTokenDraft;

  protected saving = signal(false);
  /** Errors show once the admin tried to save, then follow the value. */
  private submitted = signal(false);

  protected engineChanged = computed(() => this.engine() !== this.settings().executionEngine);
  protected onKubernetes = computed(() => this.engine() !== 'docker-runners');
  protected onRunners = computed(() => usesRunners(this.engine()));
  protected engineHint = computed(() => ENGINE_HINTS[this.engine()]);

  private maxJobsValue = computed(() => parseCount(this.maxJobs()));
  private retentionValue = computed(() => parseCount(this.retention()));
  private artifactSizeValue = computed(() => parseArtifactSize(this.artifactSize()));
  private repositorySizeValue = computed(() => parseCount(this.repositorySize()));
  private repositoriesPerUserValue = computed(() => parseCount(this.repositoriesPerUser(), 0));
  protected repositorySizeError = computed(() => (this.submitted() && this.repositorySizeValue() === undefined ? t('settings.execution.repositorySizeError') : null));
  protected repositoriesPerUserError = computed(() =>
    this.submitted() && this.repositoriesPerUserValue() === undefined ? t('settings.execution.repositoriesPerUserError') : null,
  );
  protected artifactSizeError = computed(() =>
    this.submitted() && this.artifactSizeValue() === undefined ? t('settings.execution.artifactSizeError', { max: MAX_ARTIFACT_SIZE_MB }) : null,
  );
  protected maxJobsError = computed(() => (this.submitted() && this.maxJobsValue() === undefined ? t('settings.execution.maxJobsError') : null));
  protected retentionError = computed(() => (this.submitted() && this.retentionValue() === undefined ? t('settings.execution.retentionError') : null));
  private invalid = computed(
    () =>
      this.retentionValue() === undefined ||
      this.artifactSizeValue() === undefined ||
      this.repositorySizeValue() === undefined ||
      this.repositoriesPerUserValue() === undefined ||
      (this.onRunners() && this.maxJobsValue() === undefined),
  );

  /** What "Enregistrer" sends: the changes to the fields shown, and only those. */
  private update = computed<SystemSettingsUpdate>(() => {
    const saved = this.settings();
    const update: SystemSettingsUpdate = {};
    if (this.engineChanged()) {
      update.executionEngine = this.engine();
    }
    if (this.docker() !== saved.dockerInJobs) {
      update.dockerInJobs = this.docker();
    }
    const retention = this.retentionValue();
    if (retention !== undefined && retention !== saved.logRetentionDays) {
      update.logRetentionDays = retention;
    }
    const artifactSize = this.artifactSizeValue();
    if (artifactSize !== undefined && artifactSize !== saved.maxArtifactSizeMb) {
      update.maxArtifactSizeMb = artifactSize;
    }
    const repositorySize = this.repositorySizeValue();
    if (repositorySize !== undefined && repositorySize !== saved.maxRepositorySizeMb) {
      update.maxRepositorySizeMb = repositorySize;
    }
    const repositoriesPerUser = this.repositoriesPerUserValue();
    if (repositoriesPerUser !== undefined && repositoriesPerUser !== saved.maxRepositoriesPerUser) {
      update.maxRepositoriesPerUser = repositoriesPerUser;
    }
    if (this.onKubernetes()) {
      const namespace = this.k8sValue(this.namespace(), this.namespaceEdited(), saved.k8sNamespace);
      if (namespace !== saved.k8sNamespace) {
        update.k8sNamespace = namespace;
      }
      const storageClass = this.k8sValue(this.storageClass(), this.storageClassEdited(), saved.k8sCacheStorageClass);
      if (storageClass !== saved.k8sCacheStorageClass) {
        update.k8sCacheStorageClass = storageClass;
      }
    }
    if (this.onRunners()) {
      const maxJobs = this.maxJobsValue();
      if (maxJobs !== undefined && maxJobs !== saved.maxConcurrentJobs) {
        update.maxConcurrentJobs = maxJobs;
      }
      const token = this.tokenDraft().trim();
      if (token !== '') {
        update.runnerRegistrationToken = token;
      }
    }
    return update;
  });

  /** An invalid value counts too: it is a change, just not one that can be saved yet. */
  protected dirty = computed(() => Object.keys(this.update()).length > 0 || this.invalid());

  protected setEngine(engine: ExecutionEngine): void {
    this.engine.set(engine);
  }

  protected editNamespace(value: string): void {
    this.namespace.set(value);
    this.namespaceEdited.set(true);
  }

  protected editStorageClass(value: string): void {
    this.storageClass.set(value);
    this.storageClassEdited.set(true);
  }

  protected save(): void {
    if (this.saving() || !this.dirty()) {
      return;
    }
    this.submitted.set(true);
    if (this.invalid()) {
      return;
    }
    this.saving.set(true);
    this.editor.saveSection(this.update(), t('settings.execution.saved'), (saved) => {
      this.saving.set(false);
      if (saved) {
        this.submitted.set(false);
        this.tokenDraft.set('');
      }
    });
  }

  /** Back to what is saved, the engine included. */
  protected discard(): void {
    const saved = this.settings();
    this.engine.set(saved.executionEngine);
    this.namespace.set(this.namespaceDefault());
    this.storageClass.set(this.storageClassDefault());
    this.namespaceEdited.set(false);
    this.storageClassEdited.set(false);
    this.maxJobs.set(countText(saved.maxConcurrentJobs));
    this.retention.set(countText(saved.logRetentionDays));
    this.artifactSize.set(String(saved.maxArtifactSizeMb));
    this.repositorySize.set(countText(saved.maxRepositorySizeMb));
    this.repositoriesPerUser.set(countText(saved.maxRepositoriesPerUser));
    this.docker.set(saved.dockerInJobs);
    this.tokenDraft.set('');
    this.submitted.set(false);
  }

  /** Untouched, a field keeps its saved value even when it shows the detected one; edited, empty clears it. */
  private k8sValue(shown: string, edited: boolean, saved: string | null): string | null {
    if (!edited) {
      return saved;
    }
    const trimmed = shown.trim();
    return trimmed === '' ? null : trimmed;
  }

  private namespaceDefault(): string {
    const { k8sNamespace, detectedK8sNamespace } = this.settings();
    return configuredOrDetected(k8sNamespace, detectedK8sNamespace);
  }

  private storageClassDefault(): string {
    const { k8sCacheStorageClass, detectedK8sDefaultStorageClass } = this.settings();
    return configuredOrDetected(k8sCacheStorageClass, detectedK8sDefaultStorageClass);
  }
}
