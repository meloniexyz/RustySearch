// Runs in every page before its own scripts. WebView2 does not say how a link was clicked when the
// page asks for a new tab, so this tells RustySearch when the tab should open in the background.
(() => {
  const app = window.chrome?.webview;
  if (!app) return;
  const post = app.postMessage.bind(app);
  addEventListener(
    "mousedown",
    (event) => {
      const background = event.button === 1 || (event.button === 0 && event.ctrlKey);
      if (event.isTrusted && background && !event.shiftKey) post("rustysearch:background");
    },
    true,
  );
})();
