import { computed, inject, signal } from '@angular/core';
import type { SelectOption } from '@masmarino/gabarit/select';
import { Label, LabelsService } from '../labels/labels.service';
import { Milestone, MilestonesService } from '../milestones/milestones.service';
import { t } from '../shared/i18n/translator';
import { issueTypeFilterOptions } from './issue-kind';
import { IssueType, IssueTypesService } from './issue-types/issue-types.service';

export const labelSelectOptions = (labels: Label[]): SelectOption<string>[] => labels.map((label) => ({ value: label.id, label: label.name, color: label.color }));

export const milestoneSelectOptions = (milestones: Milestone[], noneLabel: string): SelectOption<string | null>[] => [
  { value: null, label: noneLabel },
  ...milestones.map((milestone) => ({ value: milestone.id, label: milestone.title })),
];

/**
 * Type, label and milestone filters shared by the issue list and the board: selection, options and the data behind them.
 * The server applies them, so any change calls `refetch`. Call it from an injection context.
 */
export function createIssueFilters(repositoryId: () => string, refetch: () => void) {
  const labelsService = inject(LabelsService);
  const milestonesService = inject(MilestonesService);
  const typesService = inject(IssueTypesService);

  const types = signal<IssueType[]>([]);
  const labels = signal<Label[]>([]);
  const milestones = signal<Milestone[]>([]);
  const selectedLabelIds = signal<string[]>([]);
  const selectedMilestoneId = signal<string | null>(null);
  const selectedKind = signal<string | null>(null);
  const hasSelection = computed(() => selectedLabelIds().length > 0 || selectedMilestoneId() !== null || selectedKind() !== null);

  return {
    selectedLabelIds,
    selectedMilestoneId,
    selectedKind,
    hasSelection,
    kindOptions: computed(() => issueTypeFilterOptions(types())),
    labelOptions: computed(() => labelSelectOptions(labels())),
    milestoneOptions: computed(() => milestoneSelectOptions(milestones(), t('issues.allMilestones'))),
    milestoneTitleById: computed(() => new Map(milestones().map((milestone) => [milestone.id, milestone.title]))),

    /** The server filters to send with the issues request. */
    params: () => ({ labelIds: selectedLabelIds(), milestoneId: selectedMilestoneId() ?? undefined, kind: selectedKind() ?? undefined }),

    loadOptions(): void {
      typesService.list({ kind: 'repository', id: repositoryId() }).subscribe({ next: (list) => types.set(list), error: () => undefined });
      labelsService.listForRepository(repositoryId()).subscribe({ next: (list) => labels.set(list) });
      milestonesService.listForRepository(repositoryId()).subscribe({ next: (list) => milestones.set(list) });
    },

    selectLabels(labelIds: string[]): void {
      selectedLabelIds.set(labelIds);
      refetch();
    },

    selectMilestone(milestoneId: string | null): void {
      selectedMilestoneId.set(milestoneId);
      refetch();
    },

    selectKind(kind: string | null): void {
      selectedKind.set(kind);
      refetch();
    },

    /** Clears the selection and refetches only if there was one. */
    clear(): void {
      const hadSelection = hasSelection();
      selectedLabelIds.set([]);
      selectedMilestoneId.set(null);
      selectedKind.set(null);
      if (hadSelection) {
        refetch();
      }
    },
  };
}
