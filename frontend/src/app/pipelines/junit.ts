export interface FailedTest {
  name: string;
  message: string | null;
}

export interface TestResults {
  total: number;
  failed: FailedTest[];
}

/** Reads the tests of a JUnit report, whichever tool wrote it. `null` when it isn't one. */
export function readJunit(xml: string): TestResults | null {
  const document = new DOMParser().parseFromString(xml, 'application/xml');
  if (document.querySelector('parsererror')) {
    return null;
  }
  const cases = Array.from(document.querySelectorAll('testcase'));
  const failed = cases.flatMap((testCase) => {
    const failure = testCase.querySelector('failure, error');
    if (!failure) {
      return [];
    }
    const name = [testCase.getAttribute('classname'), testCase.getAttribute('name')].filter(Boolean).join(' ');
    return [{ name, message: (failure.getAttribute('message') || failure.textContent?.trim().split('\n')[0]) || null }];
  });
  return { total: cases.length, failed };
}

export function mergeResults(results: TestResults[]): TestResults {
  return { total: results.reduce((sum, result) => sum + result.total, 0), failed: results.flatMap((result) => result.failed) };
}
