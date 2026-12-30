import { HttpErrorResponse } from '@angular/common/http';
import { inject, provideAppInitializer } from '@angular/core';
import type { Meta, StoryObj } from '@storybook/angular-vite';
import { applicationConfig } from '@storybook/angular-vite';
import { expect, userEvent, within } from 'storybook/test';
import { NEVER, throwError } from 'rxjs';
import { withFerrisgitIcons } from '../../shared/layout/page-story-helpers';
import { PasswordPrompt } from './password-prompt';
import { PasswordPromptService } from './password-prompt.service';

const REQUIRED = new HttpErrorResponse({ status: 400, error: { error: 'currentPassword is required' } });
const INCORRECT = new HttpErrorResponse({ status: 400, error: { error: 'current password is incorrect' } });

/** Opens the dialog as a refused request does; `send` is what the request answers once it has the password. */
const opened = (send: Parameters<PasswordPromptService['ask']>[1]) =>
  applicationConfig({
    providers: [
      provideAppInitializer(() => {
        inject(PasswordPromptService).ask(REQUIRED, send).subscribe({ error: () => undefined });
      }),
    ],
  });

const meta: Meta<PasswordPrompt> = {
  title: 'Auth/PasswordPrompt',
  component: PasswordPrompt,
  decorators: [withFerrisgitIcons],
};
export default meta;

type Story = StoryObj<PasswordPrompt>;

export const Asking: Story = { decorators: [opened(() => NEVER)] };

export const WrongPassword: Story = {
  decorators: [opened(() => throwError(() => INCORRECT))],
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.type(await canvas.findByLabelText(/Mot de passe actuel/), 'nope');
    await userEvent.click(canvas.getByRole('button', { name: 'Confirmer' }));
    await expect(await canvas.findByText('Mot de passe actuel incorrect.')).toBeVisible();
  },
};
