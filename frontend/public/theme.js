// Runs before the first paint, so that the page never flashes in the other theme: a file of its own because the
// Content-Security-Policy refuses inline scripts. ThemeService (src/app/shared/theme) writes the choice and takes over
// once the app has started. Without a choice, the styles follow the system.
(function () {
  try {
    var theme = localStorage.getItem('ferrisgit_theme');
    if (theme === 'light' || theme === 'dark') {
      document.documentElement.setAttribute('data-theme', theme);
    }
  } catch (e) {
    // Storage can be off (private window, blocked site data): the system's theme applies.
  }
})();
