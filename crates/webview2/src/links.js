// Runs in every page before its own scripts, and tells RustySearch what WebView2 does not: when a
// page starts to draw, and when a clicked link should open its new tab in the background.
(() => {
  const app = window.chrome?.webview;
  if (!app) return;
  const post = app.postMessage.bind(app);
  // Comes once there is content and its styles are loaded, long before the end of a slow page.
  if (window === top) requestAnimationFrame(() => post("rustysearch:drawing"));
  addEventListener(
    "mousedown",
    (event) => {
      const background = event.button === 1 || (event.button === 0 && event.ctrlKey);
      if (event.isTrusted && background && !event.shiftKey) post("rustysearch:background");
    },
    true,
  );
})();
