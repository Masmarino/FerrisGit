import { directDependencies } from '../job-dependencies';
import { makeJob } from '../pipeline-story-fixtures';
import { layoutJobs } from './graph-layout';

const job = (name: string, stage: string, needs: string[] = []) => makeJob({ id: name, name, stage, needs });

describe('layoutJobs', () => {
  it('gives each stage a column, and a stage whose jobs wait for each other several', () => {
    const jobs = [job('compile', 'build'), job('image', 'publish'), job('announce', 'publish', ['image'])];
    const layout = layoutJobs(jobs, directDependencies(jobs), 1000);

    expect(layout.stages.map(({ name }) => name)).toEqual(['build', 'publish']);
    expect(layout.cards.map(({ id, column }) => [id, column])).toEqual([
      ['compile', 0],
      ['image', 1],
      ['announce', 2],
    ]);
    expect(layout.links).toHaveLength(2);
  });

  it('puts jobs level with what they wait for', () => {
    const jobs = [job('a', 'build'), job('b', 'build'), job('after-b', 'test', ['b']), job('after-a', 'test', ['a'])];
    const { cards } = layoutJobs(jobs, directDependencies(jobs), 1000);

    expect(cards.filter(({ column }) => column === 1).map(({ id }) => id)).toEqual(['after-a', 'after-b']);
  });

  it('shares the width between the columns, down to a readable card', () => {
    const jobs = [job('a', 'one'), job('b', 'two'), job('c', 'three')];
    const widthOf = (available: number) => layoutJobs(jobs, directDependencies(jobs), available).cards[0].width;

    expect(widthOf(712)).toBe(200);
    expect(widthOf(100)).toBe(176);
    expect(widthOf(5000)).toBe(232);
  });

  it('still shows jobs that wait for each other', () => {
    const jobs = [job('a', 'build', ['b']), job('b', 'build', ['a'])];
    expect(layoutJobs(jobs, directDependencies(jobs), 1000).cards).toHaveLength(2);
  });
});
