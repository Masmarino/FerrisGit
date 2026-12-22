import type { Meta, StoryObj } from '@storybook/angular-vite';
import { moduleMetadata } from '@storybook/angular-vite';
import { of } from 'rxjs';
import { RunPipelineModal } from './run-pipeline-modal';
import { MergeRequestsService } from '../../merge-requests/merge-requests.service';
import { ReleasesService } from '../../releases/releases.service';
import { PipelinesService } from '../pipelines.service';
import { withFerrisgitIcons } from '../../shared/layout/page-story-helpers';

const branches = [
  { name: 'feature/login', tipSha: 'a1', isDefault: false },
  { name: 'main', tipSha: 'b2', isDefault: true },
];
const tags = [{ name: 'v1.2.0', targetSha: 'c3' }];

const meta: Meta<RunPipelineModal> = {
  title: 'Pipelines/RunPipelineModal',
  component: RunPipelineModal,
  tags: ['autodocs'],
  decorators: [
    withFerrisgitIcons,
    moduleMetadata({
      providers: [
        { provide: MergeRequestsService, useValue: { listBranches: () => of(branches) } },
        { provide: ReleasesService, useValue: { listTags: () => of(tags) } },
        { provide: PipelinesService, useValue: { run: () => of({ id: 'pipeline-1' }) } },
      ],
    }),
  ],
  args: { repositoryId: 'repo-1' },
};

export default meta;
type Story = StoryObj<RunPipelineModal>;

/** Opens on the default branch, with no variable. */
export const Default: Story = {};
