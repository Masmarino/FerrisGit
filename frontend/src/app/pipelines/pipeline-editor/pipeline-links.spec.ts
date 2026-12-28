import { backwardPath } from './pipeline-links';

describe('backwardPath', () => {
  it('ties two jobs of one stage with a bracket on the right of the column', () => {
    const path = backwardPath({ id: 'a', column: 0, left: 0, top: 0, width: 100, height: 40 }, { id: 'b', column: 0, left: 0, top: 60, width: 100, height: 40 });

    expect(path).toBe('M 100 20 C 116 20, 116 80, 100 80');
  });
});
