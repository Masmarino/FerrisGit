import { Component, inject } from '@angular/core';
import type { Meta, StoryObj } from '@storybook/angular-vite';
import { applicationConfig } from '@storybook/angular-vite';
import { expect, waitFor } from 'storybook/test';
import { MeService } from '../../shell/me.service';
import { provideFerrisgitIcons } from '../register-icons';
import { fakeReactionsApi } from './reactions-story-helpers';
import { Reactions } from './reactions';
import { ReactionsStore } from './reactions.store';

@Component({
  selector: 'fg-reactions-demo',
  imports: [Reactions],
  providers: [ReactionsStore],
  template: `<div style="min-height: 9rem"><fg-reactions [commentId]="null" /></div>`,
})
class ReactionsDemo {
  constructor() {
    inject(ReactionsStore).load('/api/demo');
  }
}

const ALICE = { id: 'u2', username: 'alice' };
const ME = { id: 'u1', username: 'florian' };
const api = (...reactions: [name: string, emoji: string, users: { id: string; username: string }[]][]) =>
  applicationConfig({
    providers: [
      fakeReactionsApi(reactions.map(([name, emoji, users]) => ({ commentId: null, name, emoji, users }))),
      { provide: MeService, useValue: { id: () => ME.id } },
      provideFerrisgitIcons(),
    ],
  });

const meta: Meta<ReactionsDemo> = { title: 'Shared/Reactions', component: ReactionsDemo };
export default meta;
type Story = StoryObj<ReactionsDemo>;

export const None: Story = { decorators: [api()] };

export const Some: Story = { decorators: [api(['thumbs_up', '👍', [ALICE, ME]], ['heart', '❤️', [ALICE]], ['rocket', '🚀', Array.from({ length: 128 }, (_, n) => ({ id: `p${n}`, username: `personne-${n}` }))])] };

export const Choosing: Story = {
  decorators: [api(['thumbs_up', '👍', [ALICE, ME]])],
  play: async ({ canvasElement }) => {
    const add = await waitFor(() => {
      const button = canvasElement.querySelector<HTMLButtonElement>('.reactions__add');
      if (!button) throw new Error('not loaded yet');
      return button;
    });
    add.click();
    await waitFor(() => expect(canvasElement.querySelectorAll('.reactions__choice').length).toBe(8));
  },
};
