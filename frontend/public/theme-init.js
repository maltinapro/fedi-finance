// Sets the theme before the first paint (loaded as a blocking script from index.html; no inline script, so that a
// strict Content-Security-Policy works). Keep the storage key in sync with src/design/theme.ts.
;(function () {
  var stored = null
  try {
    stored = localStorage.getItem('fedifinance.theme')
  } catch (_) {
    // storage not available: follow the system
  }
  var theme =
    stored === 'light' || stored === 'dark'
      ? stored
      : window.matchMedia('(prefers-color-scheme: dark)').matches
        ? 'dark'
        : 'light'
  document.documentElement.dataset.theme = theme
})()
