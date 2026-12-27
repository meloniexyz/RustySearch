// Shows the article of a page on its own, or the whole page again. It covers the page with the article
// and hides what is below, which keeps its state and stops being drawn. Runs only when asked to.
//
// Returns "on" or "off" for what is shown now, or "none" if the page has no article.
(command, colors, loadReadability) => {
  const key = Symbol.for("rustysearch-reading");
  const paint = (host) => {
    host.style.colorScheme = colors.scheme;
    for (const name of ["background", "surface", "text", "muted", "accent"]) {
      host.style.setProperty(`--${name}`, colors[name]);
    }
  };

  const open = window[key];
  if (command === "recolor") {
    if (open) paint(open.host);
    return open ? "on" : "off";
  }
  if (open) {
    open.close();
    return "off";
  }
  if (command === "close") return "off";

  let article = null;
  try {
    // It takes the page apart, so it gets a copy. Without the serializer, the article would be text
    // that some sites do not allow to be turned into elements again.
    const Readability = loadReadability();
    article = new Readability(document.cloneNode(true), { serializer: (element) => element }).parse();
  } catch (error) {
    console.warn("RustySearch could not read the article", error);
  }
  // Less than this is a menu or a note about cookies.
  if (!article?.content || article.length < 250) return "none";

  const host = document.createElement("rustysearch-reading");
  const root = host.attachShadow({ mode: "closed" });
  const style = `
    :host { all: initial; position: fixed; inset: 0; z-index: 2147483647; overflow: auto;
      outline: none; background: var(--background); color: var(--text);
      font: 19px/1.65 "Segoe UI", system-ui, sans-serif; overflow-wrap: break-word; }
    #rustysearch-article { max-width: 680px; margin: 0 auto; padding: 48px 24px 96px; }
    #rustysearch-article > header { margin-bottom: 32px; padding-bottom: 20px; border-bottom: 1px solid var(--surface); }
    #rustysearch-article > header p { margin: 8px 0 0; font-size: 15px; color: var(--muted); }
    h1, h2, h3, h4, h5, h6 { line-height: 1.25; margin: 1.6em 0 0.5em; }
    h1 { font-size: 34px; } h2 { font-size: 26px; } h3 { font-size: 22px; }
    h4, h5, h6 { font-size: 19px; }
    #rustysearch-article > header h1 { margin: 0; }
    p, ul, ol, dl, figure, blockquote, pre, table { margin: 0 0 1.1em; }
    a { color: var(--accent); text-underline-offset: 2px; }
    img, video, svg, canvas { max-width: 100%; height: auto; }
    img { border-radius: 6px; }
    iframe { display: block; width: 100%; height: auto; aspect-ratio: 16 / 9; border: 0; }
    figure { margin-inline: 0; }
    figcaption { font-size: 15px; color: var(--muted); }
    blockquote { margin-inline: 0; padding-inline-start: 18px; border-inline-start: 3px solid var(--accent); }
    pre, code, kbd, samp { font-family: Consolas, monospace; font-size: 16px; }
    pre { padding: 14px 16px; overflow: auto; background: var(--surface); border-radius: 8px; line-height: 1.5; }
    :not(pre) > code { padding: 2px 5px; background: var(--surface); border-radius: 4px; }
    table { display: block; overflow: auto; border-collapse: collapse; font-size: 16px; }
    td, th { padding: 6px 10px; border: 1px solid var(--surface); text-align: start; vertical-align: top; }
    hr { border: 0; border-top: 1px solid var(--surface); margin: 2em 0; }
    @media print { :host { position: static; overflow: visible; } }
  `;
  if ("adoptedStyleSheets" in root) {
    // Sites can forbid style elements, but not this.
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(style);
    root.adoptedStyleSheets = [sheet];
  } else {
    root.append(Object.assign(document.createElement("style"), { textContent: style }));
  }

  const add = (parent, tag, text) => {
    const element = document.createElement(tag);
    if (text) element.textContent = text;
    parent.append(element);
    return element;
  };
  const main = add(root, "main");
  main.id = "rustysearch-article";
  main.dir = article.dir || "auto";
  main.lang = article.lang || "";
  const header = add(main, "header");
  add(header, "h1", article.title || document.title);
  const minutes = Math.max(1, Math.round(article.length / 1100));
  const about = [article.siteName || location.hostname, article.byline?.trim(), `${minutes} min read`];
  add(header, "p", about.filter(Boolean).join(" · "));
  main.append(document.importNode(article.content, true));

  // Links to a place in the article. The page itself would look for it in what is hidden.
  root.addEventListener("click", (event) => {
    const link = event.target.closest?.("a[href]");
    if (!link?.hash || link.href.split("#")[0] !== location.href.split("#")[0]) return;
    event.preventDefault();
    let name = link.hash.slice(1);
    try {
      name = decodeURIComponent(name);
    } catch {
      // Not encoded, so it is the name as it is.
    }
    const named = [...root.querySelectorAll("[id], a[name]")];
    named.find((element) => element.id === name || element.name === name)?.scrollIntoView();
  });
  // Keys of the site would change things that nobody can see.
  for (const type of ["keydown", "keypress", "keyup"]) {
    host.addEventListener(type, (event) => event.stopPropagation());
  }

  const { body } = document;
  const before = [body.style.getPropertyValue("display"), body.style.getPropertyPriority("display")];
  const place = [scrollX, scrollY];
  const close = () => {
    removeEventListener("pagehide", close);
    removeEventListener("popstate", close);
    delete window[key];
    host.remove();
    body.style.setProperty("display", ...before);
    scrollTo({ left: place[0], top: place[1], behavior: "instant" });
  };
  // The page can come back later with the state it had, or show something else without loading.
  addEventListener("pagehide", close);
  addEventListener("popstate", close);

  paint(host);
  document.documentElement.append(host);
  body.style.setProperty("display", "none", "important");
  Object.defineProperty(window, key, { value: { host, close }, configurable: true });
  // So that the arrow keys and Space scroll the article.
  host.tabIndex = -1;
  host.focus();
  return "on";
}
