/** The lines of a log that say what went wrong, numbered from 0. */
export interface LogPassage {
  from: number;
  /** Excluded. */
  to: number;
  /** Lines to mark, within the passage. */
  errors: number[];
}

const LINES_BEFORE = 2;
const LINES_AFTER = 10;
const LAST_LINES = 12;

const ERROR = /\b(error|erreur|fatal|panicked|exception|traceback|assertion)\b|\bERR!|\bFAIL(ED|URE)?\b|^\s*[✗✘×✖]|\bcommand not found\b/i;
/** Lines that speak of errors without one: a count at zero, a test about errors that passed. */
const HARMLESS = /\b(0|no) (errors?|failed|failures?)\b|\b(errors?|failed|failures?): 0\b|\.\.\. ok$|^\s*[✓✔]/i;

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[A-Za-z]/g;

/** The lines of a log, without the colours a terminal would show and without the empty last one. */
export function logLines(log: string): string[] {
  const lines = log.replace(ANSI, '').replace(/\r\n/g, '\n').split('\n');
  return lines.at(-1) === '' ? lines.slice(0, -1) : lines;
}

/** Where to look in the log of a failed job: its first error and what follows, else its end. */
export function failurePassage(lines: string[]): LogPassage {
  const isError = (line: string) => ERROR.test(line) && !HARMLESS.test(line);
  const first = lines.findIndex(isError);
  if (first === -1) {
    return { from: Math.max(0, lines.length - LAST_LINES), to: lines.length, errors: [] };
  }
  const from = Math.max(0, first - LINES_BEFORE);
  const to = Math.min(lines.length, first + LINES_AFTER);
  return { from, to, errors: lines.slice(from, to).flatMap((line, i) => (isError(line) ? [from + i] : [])) };
}
