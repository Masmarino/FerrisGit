import { JobSummary } from './pipelines.service';
import { STATUS_LABELS, durationLabel, formatDuration, groupByStage, isNearBottom, jobDurationLabel, jobGlyphStatus } from './pipeline-helpers';

const job = (id: string, stage: string, status: JobSummary['status']): JobSummary => ({
  id,
  stage,
  name: id,
  status,
  needs: [],
  tags: [],
  logs: '',
  createdAt: '2026-01-01T00:00:00Z',
  startedAt: null,
  finishedAt: null,
});

describe('groupByStage', () => {
  it('groups jobs by stage in order of first appearance', () => {
    const groups = groupByStage([job('a', 'prepare', 'success'), job('b', 'check', 'running'), job('c', 'check', 'pending')]);
    expect(groups.map((g) => g.name)).toEqual(['prepare', 'check']);
    expect(groups[1].jobs.map((j) => j.id)).toEqual(['b', 'c']);
  });

  it('returns no group for no jobs', () => {
    expect(groupByStage([])).toEqual([]);
  });
});

describe('formatDuration', () => {
  it.each([
    [0, '0\u00a0s'],
    [45_000, '45\u00a0s'],
    [192_000, '3\u00a0min\u00a012'],
    [3_900_000, '1\u00a0h\u00a005'],
    [-5_000, '0\u00a0s'],
  ])('formats %i ms as %s', (ms, expected) => {
    expect(formatDuration(ms)).toBe(expected);
  });
});

describe('durationLabel', () => {
  const now = Date.parse('2026-01-01T00:01:00Z');

  it('is a dash when the start is unknown', () => {
    expect(durationLabel(null, null, now)).toBe('—');
  });

  it('measures start to finish when finished', () => {
    expect(durationLabel('2026-01-01T00:00:00Z', '2026-01-01T00:00:45Z', now)).toBe('45\u00a0s');
  });

  it('measures start to now while unfinished', () => {
    expect(durationLabel('2026-01-01T00:00:00Z', null, now)).toBe('1\u00a0min');
  });
});

describe('isNearBottom', () => {
  it('is true within the threshold of the bottom', () => {
    expect(isNearBottom(1000, 890, 100)).toBe(true);
  });

  it('is false once scrolled up', () => {
    expect(isNearBottom(1000, 100, 100)).toBe(false);
  });
});

describe('skipped jobs', () => {
  it('are labelled "Ignoré"', () => {
    expect(STATUS_LABELS.skipped).toBe('Ignoré');
  });

  it('wear the grey cross of a canceled job in Gabarit glyphs, and keep every other status', () => {
    expect(jobGlyphStatus('skipped')).toBe('canceled');
    expect(jobGlyphStatus('failed')).toBe('failed');
    expect(jobGlyphStatus('running')).toBe('running');
  });

  it('show "ignoré" instead of a duration, others keep theirs', () => {
    const now = Date.parse('2026-01-01T00:01:00Z');
    expect(jobDurationLabel({ status: 'skipped', startedAt: null, finishedAt: null }, now)).toBe('ignoré');
    expect(jobDurationLabel({ status: 'success', startedAt: '2026-01-01T00:00:00Z', finishedAt: '2026-01-01T00:00:45Z' }, now)).toBe('45\u00a0s');
    expect(jobDurationLabel({ status: 'pending', startedAt: null, finishedAt: null }, now)).toBe('—');
  });
});
