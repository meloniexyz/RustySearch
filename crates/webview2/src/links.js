// Runs in every page before its own scripts, and tells RustySearch what WebView2 does not: when a
// page has drawn something, and when a clicked link should open its new tab in the background.
(() => {
  const app = window.chrome?.webview;
  if (!app) return;
  const post = app.postMessage.bind(app);
  // Whether the page leaves its background to the browser, which makes it white.
  const isWhite = () => {
    if (matchMedia("(prefers-color-scheme: dark)").matches) {
      // The browser draws these pages dark.
      const style = getComputedStyle(document.documentElement).colorScheme;
      const meta = document.querySelector('meta[name="color-scheme" i]')?.content ?? "";
      if ((style === "normal" ? meta : style).includes("dark")) return false;
    }
    return [document.documentElement, document.body].every((element) => {
      if (!element) return true;
      const { backgroundColor, backgroundImage } = getComputedStyle(element);
      return backgroundColor === "rgba(0, 0, 0, 0)" && backgroundImage === "none";
    });
  };
  if (window === top) {
    post("rustysearch:started");
    // Comes when the first content is on the screen, long before the end of a slow page.
    new PerformanceObserver((_, observer) => {
      observer.disconnect();
      // WebView2 can show the new colour a moment before the page. That only looks right on a page
      // that is white itself, so the others get it when they are surely there.
      setTimeout(() => post("rustysearch:drawn"), isWhite() ? 0 : 1000);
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
