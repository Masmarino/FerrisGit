import type { SelectOption } from '@masmarino/gabarit/select';
import type { Issue } from './issues.service';
import { t } from '../shared/i18n/translator';

export interface IssueKindPresentation {
  label: string;
  icon: string;
}

const KINDS: Record<Issue['kind'], IssueKindPresentation> = {
  bug: {
    get label() {
      return t('issues.kinds.bug');
    },
    icon: 'bug',
  },
  feature: {
    get label() {
      return t('issues.kinds.feature');
    },
    icon: 'sparkles',
  },
  task: {
    get label() {
      return t('issues.kinds.task');
    },
    icon: 'square-check',
  },
  epic: {
    get label() {
      return t('issues.kinds.epic');
    },
    icon: 'layers',
  },
};

/** The one place mapping an issue kind to its label and icon. An unknown kind shows its raw text with the generic icon. */
export function issueKindPresentation(kind: string): IssueKindPresentation {
  return Object.hasOwn(KINDS, kind) ? KINDS[kind as Issue['kind']] : { label: kind, icon: 'circle-dot' };
}

/** The kinds offered in the form. An epic isn't one of them, unless the edited issue is already one. */
export const issueKindOptions = (current?: Issue['kind']): SelectOption<Issue['kind']>[] =>
  (['bug', 'feature', 'task', 'epic'] as const).filter((value) => value !== 'epic' || current === 'epic').map((value) => ({ value, label: KINDS[value].label }));
