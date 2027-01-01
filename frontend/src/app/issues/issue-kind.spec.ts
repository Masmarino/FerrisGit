import { issueTypeFilterOptions, issueTypePresentation } from './issue-kind';
import { BUILT_IN_TYPES, INCIDENT, typeRef } from './issue-type-fixtures';

describe('issueTypePresentation', () => {
  it('names the built-in types in the language of the interface', () => {
    expect(BUILT_IN_TYPES.map((type) => issueTypePresentation(type).label)).toEqual(['Bug', 'Fonctionnalité', 'Tâche', 'Epic', 'Sous-tâche']);
    expect(issueTypePresentation(typeRef('feature'))).toEqual({ label: 'Fonctionnalité', icon: 'sparkles', color: '#16a34a' });
  });

  it('keeps the name someone gave, even to a built-in key', () => {
    expect(issueTypePresentation(INCIDENT).label).toBe('Incident');
    expect(issueTypePresentation({ ...typeRef('bug'), name: 'Défaut', builtIn: false }).label).toBe('Défaut');
    expect(issueTypePresentation({ ...typeRef('bug'), key: 'toString', name: 'x' }).label).toBe('x');
  });

  it('filters by every type, those no longer offered too', () => {
    const options = issueTypeFilterOptions([{ ...INCIDENT, enabled: false }]);
    expect(options.map(({ value, label }) => [value, label])).toEqual([
      [null, 'Tous les types'],
      ['incident', 'Incident'],
    ]);
  });
});
