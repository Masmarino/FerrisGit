// Issue types for specs and stories, not imported by the app.
import { IssueLevel, IssueType, IssueTypeRef } from './issue-types/issue-types.service';

export function issueType(key: string, overrides: Partial<IssueType> = {}): IssueType {
  return {
    key,
    name: key,
    description: '',
    icon: 'circle-dot',
    color: '#6b7280',
    level: 'standard',
    template: '',
    fields: [],
    enabled: true,
    isDefault: false,
    origin: 'repository',
    groupId: null,
    own: true,
    redefines: false,
    issueCount: 0,
    ...overrides,
  };
}

const builtIn = (key: string, name: string, icon: string, color: string, level: IssueLevel = 'standard') =>
  issueType(key, { name, icon, color, level, origin: 'builtIn', own: false, isDefault: key === 'task' });

/** What a repository offers before anyone changes it. */
export const BUILT_IN_TYPES: IssueType[] = [
  builtIn('bug', 'Bug', 'bug', '#dc2626'),
  builtIn('feature', 'Feature', 'sparkles', '#16a34a'),
  builtIn('task', 'Task', 'square-check', '#2563eb'),
  builtIn('epic', 'Epic', 'layers', '#7c3aed', 'epic'),
  builtIn('subtask', 'Sub-task', 'list-todo', '#0891b2', 'subtask'),
];

export const INCIDENT = issueType('incident', {
  name: 'Incident',
  description: 'Un service est en panne',
  icon: 'flag',
  color: '#ea580c',
  template: '## Impact\n',
  issueCount: 3,
  fields: [
    { key: 'severity', name: 'Gravité', kind: 'select', required: true, options: ['Basse', 'Haute'] },
    { key: 'users', name: 'Personnes touchées', kind: 'number', required: false, options: [] },
    { key: 'seen-on', name: 'Vu le', kind: 'date', required: false, options: [] },
    { key: 'report', name: 'Rapport', kind: 'url', required: false, options: [] },
    { key: 'public', name: 'Annoncé', kind: 'checkbox', required: false, options: [] },
  ],
});

/** What an issue of this type carries. */
export function typeRef(type: string | IssueType): IssueTypeRef {
  const known = typeof type === 'string' ? (BUILT_IN_TYPES.find(({ key }) => key === type) ?? issueType(type)) : type;
  const { key, name, icon, color, level, origin } = known;
  return { key, name, icon, color, level, builtIn: origin === 'builtIn' };
}
