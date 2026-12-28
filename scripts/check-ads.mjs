// Visits real sites in a running WebView2 page, and counts the ads that got through and those that did not.
//   node check-ads.mjs 9333 result.json
import { writeFileSync } from "node:fs";
const [port, output] = process.argv.slice(2);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const SITES = [
  "https://www.speedtest.net/",
  "https://www.w3schools.com/html/",
  "https://www.dailymail.co.uk/home/index.html",
  "https://www.hurriyet.com.tr/",
  "https://www.accuweather.com/",
  "https://www.independent.co.uk/",
];
// Music videos that nearly always start with an ad.
const VIDEOS = ["kJQP7kiw5Fk", "JGwWNGJdvx8", "OPf0YbXqDm0", "fJ9rUzIMcZQ"];
const AD_HOSTS =
  /(^|\.)(doubleclick\.net|googlesyndication\.com|googleadservices\.com|adnxs\.com|amazon-adsystem\.com|criteo\.(com|net)|taboola\.com|outbrain\.com|pubmatic\.com|rubiconproject\.com|openx\.net|casalemedia\.com|adform\.net|teads\.tv|smartadserver\.com|3lift\.com)$/;

async function findPage() {
  let last = null;
  for (let attempt = 0; attempt < 60; attempt++) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      last = pages.map((page) => `${page.type} ${page.url}`);
      const page = pages.find((page) => page.type === "page" && page.url.startsWith("https://example.com"));
      if (page) return page;
    } catch (error) {
      last = error.cause ?? error;
    }
    await sleep(500);
  }
  throw new Error(`the page never opened: ${last}`);
}

const socket = new WebSocket((await findPage()).webSocketDebuggerUrl);
await new Promise((open, fail) => {
  socket.onopen = open;
  socket.onerror = fail;
});
const waiting = new Map();
let next = 1;
let asked = new Map();
let through = new Map();
let blocked = 0;
function send(method, params = {}, sessionId) {
  const id = next++;
  socket.send(JSON.stringify({ id, method, params, sessionId }));
  return Promise.race([new Promise((done) => waiting.set(id, done)), sleep(15000)]);
}
// Frames of other sites are looked into as well, since most ads sit in those.
function watch(sessionId) {
  send("Network.enable", {}, sessionId);
  send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }, sessionId);
}
socket.onmessage = ({ data }) => {
  const { id, method, params, result, sessionId } = JSON.parse(data);
  if (id) return waiting.get(id)?.(result);
  if (method === "Target.attachedToTarget") watch(params.sessionId);
  const request = `${sessionId} ${params?.requestId}`;
  if (method === "Network.requestWillBeSent" && URL.canParse(params.request.url)) {
    const host = new URL(params.request.url).hostname;
    if (AD_HOSTS.test(host)) asked.set(request, host);
  }
  // The ad blocker answers some requests itself, with a script that does nothing.
  const own = params?.response?.url?.startsWith("chrome-extension:");
  if (method === "Network.responseReceived" && asked.has(request) && own) blocked++;
  if (method === "Network.responseReceived" && asked.has(request) && !own) {
    const host = asked.get(request);
    through.set(host, (through.get(host) ?? 0) + 1);
  }
  if (method === "Network.loadingFailed" && asked.has(request) && params.errorText === "net::ERR_BLOCKED_BY_CLIENT") blocked++;
};
async function evaluate(expression) {
  const params = { expression, returnByValue: true, awaitPromise: true, userGesture: true };
  return (await send("Runtime.evaluate", params))?.result?.value;
}
async function open(url) {
  await send("Page.navigate", { url: "about:blank" });
  await sleep(500);
  asked = new Map();
  through = new Map();
  blocked = 0;
  await send("Page.navigate", { url });
}
const requests = () => ({
  adRequestsAnswered: [...through.values()].reduce((sum, count) => sum + count, 0),
  adRequestsBlocked: blocked,
  adHosts: [...through.keys()].join(" "),
});

watch();
const results = [];
for (const url of SITES) {
  await open(url);
  await sleep(4000);
  await evaluate("window.scrollTo(0, 1500)");
  await sleep(6000);
  const page = await evaluate(`(() => {
    const shown = (e) => { const r = e.getBoundingClientRect(); return r.width > 50 && r.height > 50 && getComputedStyle(e).visibility !== "hidden"; };
    const ads = 'iframe[id^="google_ads_iframe"], iframe[src*="googlesyndication"], iframe[src*="doubleclick"], ins.adsbygoogle, div[id^="div-gpt-ad"], div[id^="taboola-"]';
    return { title: document.title, adBoxesShown: [...document.querySelectorAll(ads)].filter(shown).length };
  })()`);
  results.push({ url, ...page, ...requests() });
  console.log(results.at(-1));
}
for (const video of VIDEOS) {
  await open(`https://www.youtube.com/watch?v=${video}`);
  const seen = { adSeconds: 0, played: 0, message: null };
  for (let second = 0; second < 25; second++) {
    await sleep(1000);
    const now = await evaluate(`(() => {
      const player = document.querySelector("#movie_player"), video = player?.querySelector("video");
      if (video?.paused) video.play().catch(() => {});
      return {
        title: document.title,
        ad: !!player?.matches(".ad-showing, .ad-interrupting"),
        time: video?.currentTime ?? 0,
        adsInAnswer: player?.getPlayerResponse?.()?.adPlacements?.length ?? 0,
        message: document.querySelector("yt-playability-error-supported-renderers, .ytp-error, ytd-enforcement-message-view-model")?.innerText ?? null,
      };
    })()`);
    if (!now) continue;
    if (now.ad) seen.adSeconds++;
    else seen.played = Math.max(seen.played, now.time);
    seen.title = now.title;
    seen.adsInAnswer = now.adsInAnswer;
    seen.message ??= now.message;
  }
  results.push({ url: `youtube ${video}`, ...seen, ...requests() });
  console.log(results.at(-1));
}
writeFileSync(output, JSON.stringify(results, null, 2));
process.exit(0);
