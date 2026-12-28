import { linesOfJob } from './yaml-lines';

const YAML = ['stages:', '- build', 'jobs:', '  compile:', '    script:', '    - make', '  "on":', '    script: []', '', 'cache:', '  compile: x', ''].join('\n');

describe('linesOfJob', () => {
  it('takes a job up to the next one', () => {
    expect(linesOfJob(YAML, 'compile')).toEqual({ from: 3, to: 6 });
  });

  it('finds a quoted name, and stops before what follows the jobs', () => {
    expect(linesOfJob(YAML, 'on')).toEqual({ from: 6, to: 8 });
  });

  it('finds nothing for a job or a file without it', () => {
    expect(linesOfJob(YAML, 'script')).toBeNull();
    expect(linesOfJob('', 'compile')).toBeNull();
  });
});
