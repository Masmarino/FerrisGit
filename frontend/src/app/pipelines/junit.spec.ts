import { mergeResults, readJunit } from './junit';

describe('readJunit', () => {
  it('counts the tests and names those that failed, with the reason', () => {
    const results = readJunit(`<testsuites><testsuite>
      <testcase classname="forecast" name="wind"><failure message="unknown wind">stack</failure></testcase>
      <testcase name="rain"><error>\n  boom\n  stack</error></testcase>
      <testcase name="sun"/>
    </testsuite></testsuites>`);

    expect(results).toEqual({
      total: 3,
      failed: [
        { name: 'forecast wind', message: 'unknown wind' },
        { name: 'rain', message: 'boom' },
      ],
    });
  });

  it('gives nothing for a file it cannot read', () => {
    expect(readJunit('not xml')).toBeNull();
  });
});

describe('mergeResults', () => {
  it('adds up several reports', () => {
    const one = { total: 2, failed: [{ name: 'a', message: null }] };
    expect(mergeResults([one, { total: 3, failed: [] }])).toEqual({ total: 5, failed: one.failed });
  });
});
