import type { SelectOption } from '@masmarino/gabarit/select';
import { t } from '../shared/i18n/translator';
import type { IssueType, IssueTypeRef } from './issue-types/issue-types.service';

export interface IssueTypePresentation {
  label: string;
  icon: string;
  color: string;
}

const BUILT_IN_NAMES: Record<string, () => string> = {
  bug: () => t('issues.kinds.bug'),
  feature: () => t('issues.kinds.feature'),
  task: () => t('issues.kinds.task'),
  epic: () => t('issues.kinds.epic'),
  subtask: () => t('issues.kinds.subtask'),
};

/** The one place naming a type: a built-in one in the language of the interface, the others as they were written. */
export function issueTypePresentation(type: IssueTypeRef | IssueType): IssueTypePresentation {
  const builtIn = 'builtIn' in type ? type.builtIn : type.origin === 'builtIn';
  const name = builtIn && Object.hasOwn(BUILT_IN_NAMES, type.key) ? BUILT_IN_NAMES[type.key]() : type.name;
  return { label: name, icon: type.icon, color: type.color };
}

export const issueTypeOptions = (types: readonly IssueType[]): SelectOption<string>[] => types.map((type) => ({ value: type.key, ...issueTypePresentation(type) }));

/** Types that are no longer offered too: issues still have them. */
export const issueTypeFilterOptions = (types: readonly IssueType[]): SelectOption<string | null>[] => [{ value: null, label: t('issues.allKinds') }, ...issueTypeOptions(types)];
