// Runs in every page before its own scripts, and tells RustySearch what WebView2 does not: when a
// page has drawn something, and when a clicked link should open its new tab in the background.
(() => {
  const app = window.chrome?.webview;
  if (!app) return;
  const post = app.postMessage.bind(app);
  if (window === top) {
    post("rustysearch:started");
    // Comes when the first content is on the screen, long before the end of a slow page.
    new PerformanceObserver((_, observer) => {
      observer.disconnect();
      post("rustysearch:drawn");
    }).observe({ type: "paint", buffered: true });
  }
  addEventListener(
    "mousedown",
    (event) => {
      const background = event.button === 1 || (event.button === 0 && event.ctrlKey);
      if (event.isTrusted && background && !event.shiftKey) post("rustysearch:background");
    },
    true,
  );
})();
