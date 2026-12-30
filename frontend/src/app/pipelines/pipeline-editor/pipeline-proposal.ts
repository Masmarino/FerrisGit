import { HttpErrorResponse } from '@angular/common/http';
import { Component, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { Textarea } from '@masmarino/gabarit/textarea';
import { t } from '../../shared/i18n/translator';
import { PipelineDefinitionsService } from './pipeline-definitions.service';
import { PipelineDocument } from './pipeline-document';

/** Why a proposal failed, as the dialog explains it. */
type Failure = 'changed' | 'refused' | 'failed';

/** Sends the edited pipeline as a merge request, once its title and description are given. */
@Component({
  selector: 'fg-pipeline-proposal',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Alert, Button, GbtInput, Modal, Textarea],
  templateUrl: './pipeline-proposal.html',
  styleUrl: './pipeline-proposal.scss',
})
export class PipelineProposal {
  repositoryId = input.required<string>();
  doc = input.required<PipelineDocument>();

  /**
   * Called with the id of the merge request, once it is opened. Not an output, which would say nothing if the reader left
   * the editor while it was being sent.
   */
  proposed = input.required<(mergeRequestId: string) => void>();
  /** The file changed in the meantime, and the reader wants to start again from the new one. */
  reopen = output<void>();

  private definitions = inject(PipelineDefinitionsService);

  readonly isOpen = signal(false);
  protected saving = signal(false);
  protected failure = signal<{ kind: Failure; detail: string } | null>(null);
  protected title = signal('');
  protected description = signal('');

  open(): void {
    this.title.set(this.doc().source() === 'new' ? t('pipelines.editor.addPipeline') : t('pipelines.editor.editPipeline'));
    this.description.set('');
    this.failure.set(null);
    this.isOpen.set(true);
  }

  close(): void {
    if (!this.saving()) {
      this.isOpen.set(false);
    }
  }

  /** Pushes the file to a new branch with a merge request. */
  protected save(): void {
    const doc = this.doc();
    const baseSha = doc.file()?.baseSha;
    if (!baseSha || this.saving()) {
      return;
    }
    this.saving.set(true);
    this.failure.set(null);
    this.definitions.propose(this.repositoryId(), { yaml: doc.yaml(), baseSha, title: this.title().trim(), description: this.description().trim() }).subscribe({
      next: (proposal) => {
        this.saving.set(false);
        this.isOpen.set(false);
        this.proposed()(proposal.mergeRequestId);
      },
      error: (error: HttpErrorResponse) => {
        this.saving.set(false);
        const detail = typeof error.error?.error === 'string' ? error.error.error : '';
        this.failure.set({ kind: error.status === 409 ? 'changed' : error.status === 400 ? 'refused' : 'failed', detail });
      },
    });
  }
}
