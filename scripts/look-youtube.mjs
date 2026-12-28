// Temporary: plays videos in a running WebView2 page and notes in detail what happens when one does not play.
import { writeFileSync } from "node:fs";
const [port, output, firstTry = "0"] = process.argv.slice(2);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
let page;
for (let i = 0; i < 60 && !page; i++) {
  try {
    page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((p) => p.type === "page" && p.url.startsWith("https://example.com"));
  } catch {}
  if (!page) await sleep(500);
}
if (!page) throw new Error("the page never opened");
const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((open, fail) => ((socket.onopen = open), (socket.onerror = fail)));
const waiting = new Map();
let next = 1;
let start = Date.now();
let net = [];
let requests = new Map();
const send = (method, params = {}) => {
  const id = next++;
  socket.send(JSON.stringify({ id, method, params }));
  return Promise.race([new Promise((done) => waiting.set(id, done)), sleep(10000).then(() => "no answer in 10 s")]);
};
const at = () => ((Date.now() - start) / 1000).toFixed(1);
const short = (url) => {
  const from = new URL(url, "https://none.invalid");
  if (!from.pathname.endsWith("videoplayback")) return url.split("?")[0].slice(0, 90);
  const keep = ["expire", "itag", "ctier", "oad", "sabr", "source", "c", "xpc", "spc", "gir", "mime"];
  return `${from.host} videoplayback ${keep.filter((k) => from.searchParams.has(k)).map((k) => `${k}=${from.searchParams.get(k)}`.slice(0, 40)).join("&")}`;
};
socket.onmessage = ({ data }) => {
  const { id, method, params, result, error } = JSON.parse(data);
  if (id) return waiting.get(id)?.(result ?? error);
  if (method === "Network.requestWillBeSent") requests.set(params.requestId, { url: params.request.url, type: params.type, since: at(), state: "waiting", method: params.request.method });
  if (method === "Network.requestWillBeSent" && /\/youtubei\/v1\/player/.test(params.request.url)) {
    const body = params.request.postData ?? "";
    const pick = (name) => body.match(new RegExp(`"${name}":"([^"]{0,260})"`))?.[1];
    net.push(`${at()} ASKED player screen=${pick("clientScreen")} params=${pick("params")} agent=${pick("userAgent")?.slice(0, 80)} referer=${pick("referer")}`);
  }
  const request = requests.get(params?.requestId);
  if (method === "Network.responseReceived" && request) {
    request.state = `${params.response.status} ${params.response.protocol}`;
    const watched = params.type === "Document" || /googlevideo|\/youtubei\/v1\/player|base\.js/.test(request.url);
    if (watched || params.response.status >= 400) net.push(`${at()} ${request.method} ${request.state} ${params.response.fromServiceWorker ? "sw " : ""}${short(request.url)}`);
  }
  if (method === "Network.loadingFinished") requests.delete(params.requestId);
  if (method === "Network.loadingFailed" && request) {
    net.push(`${at()} ${request.method} FAILED ${params.errorText} ${params.blockedReason ?? ""} ${short(request.url)}`);
    requests.delete(params.requestId);
  }
  if (method === "Runtime.exceptionThrown") net.push(`${at()} EXCEPTION ${(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text).slice(0, 200)}`);
};
for (const domain of ["Network", "Runtime", "Page"]) await send(`${domain}.enable`);
const results = [];
for (const video of ["kJQP7kiw5Fk", "JGwWNGJdvx8", "OPf0YbXqDm0"]) {
  await send("Page.navigate", { url: "about:blank" });
  await sleep(500);
  start = Date.now();
  net = [];
  requests = new Map();
  const navigate = JSON.stringify(await send("Page.navigate", { url: `https://www.youtube.com/watch?v=${video}` })).slice(0, 200);
  const steps = [];
  let played = 0;
  let adSeconds = 0;
  let result0;
  // Ways to get a video going that did not start, tried one after the other.
  const ways = [
    ["playVideo", `document.querySelector("#movie_player").playVideo()`],
    ["loadVideoById", `document.querySelector("#movie_player").loadVideoById("${video}")`],
    ["reload", "location.reload()"],
  ];
  const tried = [];
  let number = Number(firstTry);
  for (let second = 0; second < 20; second++) {
    await sleep(1000);
    const answer = await send("Runtime.evaluate", {
      returnByValue: true, userGesture: true,
      expression: `(() => {
        const player = document.querySelector("#movie_player"), video = player?.querySelector("video");
        return { page: document.readyState, seen: document.visibilityState, player: player?.getPlayerState?.(), ad: !!player?.matches(".ad-showing, .ad-interrupting"),
          time: video?.currentTime, ready: video?.readyState, net: video?.networkState, error: video?.error?.message, buffered: video?.buffered.length ? video.buffered.end(0) : 0,
          status: player?.getPlayerResponse?.()?.playabilityStatus?.status };
      })()`,
    });
    const now = answer?.result?.value;
    steps.push(now ? Object.values(now).map((v) => (typeof v === "number" ? +v.toFixed(1) : v ?? "-")).join(" ") : String(answer).slice(0, 60));
    if (second >= 6 && !played && !adSeconds && !now?.time && (second - 6) % 4 === 0 && tried.length < 0) {
      const [name, code] = ways[number++ % ways.length];
      tried.push(`${second + 1} s ${name}`);
      net.push(`${at()} TRY ${name}`);
      await send("Runtime.evaluate", { userGesture: true, expression: code });
    }
    if (now?.ad) adSeconds++;
    else if (now?.time > 0.2) result0 ??= second + 1;
    if (!now?.ad) played = Math.max(played, now?.time ?? 0);
  }
  const about = (await send("Runtime.evaluate", { returnByValue: true, expression: `(() => {
    const answer = document.querySelector("#movie_player")?.getPlayerResponse?.();
    return { player: [...document.scripts].find((s) => s.src.includes("base.js"))?.src.match(/player\\/(.*?)\\.vflset/)?.[1], ads: answer?.adPlacements?.length ?? 0, slots: answer?.adSlots?.length ?? 0,
      sabr: !!answer?.streamingData?.serverAbrStreamingUrl, agent: window.ytcfg?.data_?.INNERTUBE_CONTEXT?.client?.userAgent?.slice(0, 90), signedIn: window.ytcfg?.get?.("LOGGED_IN") };
  })()` }))?.result?.value;
  const result = { video, played: +played.toFixed(1), adSeconds, startedAt: result0, tried: tried.join(", "), ...about };
  result.video = video;
  result.playback = net.filter((line) => line.includes("videoplayback") || line.includes("ASKED")).slice(0, 8);
  if (!(result0 <= 3)) Object.assign(result, { navigate, steps, net: net.slice(0, 60), unanswered: [...requests.values()].slice(0, 25).map((r) => `${r.since} ${r.type} ${r.state} ${short(r.url)}`) });
  results.push(result);
  console.log(result);
}
writeFileSync(output, JSON.stringify(results, null, 2));
process.exit(0);
