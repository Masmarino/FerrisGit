import { splitLabel } from './label-scope';

describe('splitLabel', () => {
  it('cuts at the last slash', () => {
    expect(splitLabel('Priority/High')).toEqual({ scope: 'Priority', value: 'High' });
    expect(splitLabel(' Team/Backend/API v2 ')).toEqual({ scope: 'Team/Backend', value: 'API v2' });
  });

  it('leaves the other names whole', () => {
    for (const name of ['bug', 'UI / UX', 'UI/ UX', 'UI /UX', '/high', 'priority/', '/', '']) {
      expect(splitLabel(name), name).toBeNull();
    }
  });
});
