// Runs in <head>: apply the saved theme before first paint, so there is no flash of the wrong one.
if (window.api?.isMac) document.documentElement.classList.add('mac');
if (window.api?.native) document.documentElement.classList.add('rust');
try {
  const m = localStorage.getItem('theme') || 'system';
  document.documentElement.dataset.theme = m === 'system' ? (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light') : m;
} catch {}
