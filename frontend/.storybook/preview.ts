import { LOCALE_ID } from '@angular/core';
import { applicationConfig, type Preview } from '@storybook/angular-vite';
import { inTheme } from '../src/app/shared/layout/page-story-helpers';
import { provideStorybookTransloco } from './transloco';

const preview: Preview = {
  parameters: {
    controls: { expanded: true },
  },
  // Every story can be looked at in both themes: from the toolbar, or with `&globals=theme:dark` in the address.
  globalTypes: {
    theme: {
      description: 'Theme',
      toolbar: { icon: 'circlehollow', items: ['system', 'light', 'dark'], dynamicTitle: true },
    },
  },
  initialGlobals: { theme: 'system' },
  // Gabarit's format pipes (gbtRelativeTime, gbtDateTime, gbtBytes) fall back to Angular's
  // LOCALE_ID, 'en-US' by default; the app itself sets it in app.config.ts. Every story needs it too.
  decorators: [applicationConfig({ providers: [{ provide: LOCALE_ID, useValue: 'fr-FR' }, ...provideStorybookTransloco()] }), (story, context) => inTheme(context.globals['theme'])(story, context)],
};

export default preview;
