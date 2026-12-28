import { failurePassage, logLines } from './log-passage';

describe('logLines', () => {
  it('leaves out terminal colours and the empty last line', () => {
    expect(logLines('\u001b[31mred\u001b[0m\r\nplain\n')).toEqual(['red', 'plain']);
    expect(logLines('')).toEqual([]);
  });
});

describe('failurePassage', () => {
  const filler = (count: number) => Array.from({ length: count }, (_, i) => `step ${i}`);

  it('starts a little before the first error and marks each', () => {
    const lines = [...filler(50), 'test wind ... FAILED', "thread 'wind' panicked at src/a.rs:29:", '  left: 1', ...filler(20)];

    expect(failurePassage(lines)).toEqual({ from: 48, to: 60, errors: [50, 51] });
  });

  it.each(['12 passed; 0 failed', 'test parse_error ... ok', 'Found 0 errors', '  ✓ shows an error', 'Compiling thiserror v2.0.0'])('does not take "%s" for an error', (line) => {
    expect(failurePassage([line]).errors).toEqual([]);
  });

  it('shows the end of a log that names no error', () => {
    expect(failurePassage(filler(40))).toEqual({ from: 28, to: 40, errors: [] });
  });
});
