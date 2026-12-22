import type { Meta, StoryObj } from '@storybook/angular-vite';
import { PipelineReports } from './pipeline-reports';
import { PipelineReport } from '../pipelines.service';

const report = (overrides: Partial<PipelineReport>): PipelineReport => ({
  id: 'r1',
  jobId: 'j1',
  jobName: 'unit-tests',
  format: 'junit',
  name: 'unit',
  sizeBytes: 18_432,
  createdAt: '2026-03-01T10:02:00Z',
  fileName: 'unit-tests-unit.junit.xml',
  ...overrides,
});

const meta: Meta<PipelineReports> = {
  title: 'Pipelines/PipelineReports',
  component: PipelineReports,
  tags: ['autodocs'],
  args: {
    reports: [
      report({}),
      report({ id: 'r2', format: 'lcov', name: 'rust', sizeBytes: 524_288 }),
      report({ id: 'r3', jobId: 'j2', jobName: 'security-scan', format: 'sarif', name: 'sarif', sizeBytes: 96_000 }),
      report({ id: 'r4', jobId: 'j3', jobName: 'sbom', format: 'cyclonedx', name: 'container-image-with-a-rather-long-name', sizeBytes: 2_400_000 }),
      report({ id: 'r5', jobId: 'j4', jobName: null, format: 'cobertura', name: 'cobertura', sizeBytes: 12_000 }),
    ],
    downloading: null,
  },
};

export default meta;
type Story = StoryObj<PipelineReports>;

export const Default: Story = {};

export const Downloading: Story = {
  args: { downloading: 'r2' },
};

/** A pipeline whose jobs attached nothing shows no section at all. */
export const None: Story = {
  args: { reports: [] },
};
