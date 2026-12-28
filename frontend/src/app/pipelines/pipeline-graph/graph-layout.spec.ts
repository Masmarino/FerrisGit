import { directDependencies } from '../job-dependencies';
import { makeJob } from '../pipeline-story-fixtures';
import { layoutJobs } from './graph-layout';

const job = (name: string, stage: string, needs: string[] = []) => makeJob({ id: name, name, stage, needs });

const layoutOf = (jobs: ReturnType<typeof job>[], available = 1000) => layoutJobs(jobs, directDependencies(jobs), available, () => 100);
const names = (jobs: { name: string }[]) => jobs.map(({ name }) => name);

describe('layoutJobs', () => {
  it('puts in one card the jobs that wait for the same ones and that the same ones wait for', () => {
    const { cards, links } = layoutOf([job('compile', 'build'), job('unit', 'test'), job('lint', 'test'), job('docs', 'test', ['compile']), job('deploy', 'publish', ['unit', 'lint'])]);

    expect(cards.map((card) => names(card.jobs))).toEqual([['compile'], ['unit', 'lint'], ['docs'], ['deploy']]);
    expect(links.map(({ from, to }) => `${from}>${to}`).sort()).toEqual(['compile>docs', 'compile>unit', 'unit>deploy']);
    expect(cards.map(({ hasLinksIn, hasLinksOut }) => [hasLinksIn, hasLinksOut])).toEqual([
      [false, true],
      [true, true],
      [true, false],
      [true, false],
    ]);
  });

  it('gives each stage a column, and a stage whose jobs wait for each other several', () => {
    const { stages, cards } = layoutOf([job('compile', 'build'), job('image', 'publish'), job('announce', 'publish', ['image'])]);
    const [compile, image, announce] = cards;

    expect(stages).toEqual([
      { name: 'build', left: compile.left },
      { name: 'publish', left: image.left },
    ]);
    expect(announce.left).toBeGreaterThan(image.left + image.width);
  });

  it('never draws a link under a card nor cards over each other', () => {
    const { cards, links } = layoutOf([
      job('deps', 'prepare'),
      job('lockfile', 'prepare'),
      job('core', 'build', ['deps']),
      job('web', 'build', ['deps']),
      job('docs', 'build', ['lockfile']),
      job('unit-core', 'test', ['core']),
      job('unit-web', 'test', ['web']),
      job('e2e', 'test', ['core', 'web']),
      job('lint', 'test', ['deps']),
      job('licences', 'test', ['lockfile']),
      job('image', 'package', ['unit-core', 'unit-web', 'e2e', 'lint']),
      job('changelog', 'package', ['docs']),
      job('registry', 'publish', ['image']),
      job('site', 'publish', ['docs', 'web', 'image']),
      job('announce', 'publish', ['registry', 'changelog']),
    ]);

    for (const { from, to, d } of links) {
      const ends = [...d.matchAll(/(?:[ML]|, )\s*(\S+) ([^\s,]+)(?= [LC]|$)/g)].map(([, x, y]) => [Number(x), Number(y)]);
      const under = cards.filter((card) =>
        ends.slice(1).some(([x, y], i) => Math.max(x, ends[i][0]) > card.left && Math.min(x, ends[i][0]) < card.left + card.width && Math.max(y, ends[i][1]) > card.top && Math.min(y, ends[i][1]) < card.top + card.height),
      );
      expect(`${from}>${to}: ${under.map(({ id }) => id).join()}`).toBe(`${from}>${to}: `);
    }
    for (const card of cards) {
      expect(cards.filter((other) => other !== card && other.left === card.left && other.top < card.top + card.height && card.top < other.top + other.height)).toEqual([]);
    }
  });

  it('gives the room to the links, then to the cards, and never less than their text to these', () => {
    const jobs = [job('a', 'one'), job('b', 'two')];
    const at = (available: number) => {
      const [first, second] = layoutOf(jobs, available).cards;
      return { width: first.width, gap: second.left - first.width };
    };

    expect(at(50)).toEqual({ width: 100, gap: 44 });
    expect(at(290)).toEqual({ width: 100, gap: 90 });
    expect(at(5000)).toEqual({ width: 148, gap: 112 });
  });

  it('still shows jobs that wait for each other, and nothing without jobs', () => {
    expect(layoutOf([job('a', 'build', ['b']), job('b', 'build', ['a'])]).cards.flatMap((card) => names(card.jobs))).toEqual(['a', 'b']);
    expect(layoutOf([])).toMatchObject({ cards: [], links: [], width: 0 });
  });
});
