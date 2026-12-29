// Looks at what a tab that plays sound costs while nobody sees it, and tries ways to make it lighter.
//   node probe.mjs 9333 <process id> <rustysearch.exe>
import { execFileSync, spawn } from "node:child_process";
const [port, id, program] = process.argv.slice(2);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const pages = async () => (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).filter((p) => p.type === "page");

async function connect(match) {
  for (let attempt = 0; attempt < 80; attempt++) {
    const page = (await pages().catch(() => [])).find((p) => p.url.includes(match));
    if (page) {
      const socket = new WebSocket(page.webSocketDebuggerUrl);
      await new Promise((ok, no) => { socket.onopen = ok; socket.onerror = no; });
      const waiting = new Map();
      let next = 1;
      socket.onmessage = ({ data }) => { const m = JSON.parse(data); waiting.get(m.id)?.(m.result ?? m.error); };
      const send = (method, params = {}) => {
        const n = next++;
        socket.send(JSON.stringify({ id: n, method, params }));
        return Promise.race([new Promise((done) => waiting.set(n, done)), sleep(15000)]);
      };
      const run = async (expression) => {
        const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true, userGesture: true });
        return r?.result?.value ?? r?.exceptionDetails?.exception?.description;
      };
      return { send, run, close: () => socket.close() };
    }
    await sleep(500);
  }
  throw new Error(`no page with ${match}`);
}
const memory = () => JSON.parse(execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", `${import.meta.dirname}\\memory.ps1`, "-Id", id], { encoding: "utf8" }));
function open(url) {
  spawn(program, ["--engine", "webview2", url], { stdio: "ignore" });
}
let before = null;
async function look(what, page) {
  const list = memory();
  const kinds = {};
  let cpu = 0;
  for (const p of list) {
    (kinds[p.kind] ??= []).push(p.used);
    cpu += p.cpu;
  }
  const time = Date.now();
  const load = before ? `${((100 * (cpu - before.cpu)) / ((time - before.time) / 1000)).toFixed(1)}% of a core` : "";
  before = { cpu, time };
  const sum = (key) => Math.round(list.reduce((all, p) => all + p[key], 0));
  console.log(`## ${what}: ${sum("used")} MB used, ${sum("committed")} committed, ${load}`);
  console.log("  ", Object.entries(kinds).map(([k, v]) => `${k} ${v.sort((a, b) => b - a).join("+")}`).join(", "));
  if (page) console.log("  ", JSON.stringify(await page.run(STATE)));
}
const STATE = `(() => {
  const player = document.querySelector("#movie_player"), video = player?.querySelector("video") ?? document.querySelector("video");
  const seconds = (b) => { let s = 0; for (let i = 0; i < b.length; i++) s += b.end(i) - b.start(i); return Math.round(s); };
  const old = window.__probe ?? {};
  const q = video?.getVideoPlaybackQuality();
  const now = { at: performance.now(), time: video?.currentTime, frames: q?.totalVideoFrames, dropped: q?.droppedVideoFrames };
  window.__probe = now;
  if (video && !window.__waits) { window.__waits = { count: 0 }; video.addEventListener("waiting", () => window.__waits.count++); }
  return {
    visible: document.visibilityState, paused: video?.paused, ad: !!player?.matches(".ad-showing"),
    played: old.at ? +(((now.time - old.time) * 1000) / (now.at - old.at)).toFixed(2) : null, framesDecoded: old.at ? now.frames - old.frames : null,
    waits: window.__waits?.count, size: video?.videoWidth + "x" + video?.videoHeight, quality: player?.getPlaybackQuality?.(), levels: player?.getAvailableQualityLevels?.().join(" "),
    bufferedSeconds: video ? seconds(video.buffered) : null, ahead: video?.buffered.length ? Math.round(video.buffered.end(video.buffered.length - 1) - video.currentTime) : null,
    heap: Math.round((performance.memory?.usedJSHeapSize ?? 0) / 1e6), elements: document.querySelectorAll("*").length,
  };
})()`;
const START = `(async () => {
  for (let i = 0; i < 40; i++) {
    const player = document.querySelector("#movie_player");
    if (player?.playVideo) { if (player.getPlayerState() !== 1) player.playVideo(); else return "plays"; }
    await new Promise((d) => setTimeout(d, 500));
  }
  return "did not start: " + (document.querySelector("yt-playability-error-supported-renderers, .ytp-error")?.innerText ?? document.title);
})()`;

let page = await connect("youtube.com");
console.log(await page.run(START), await page.run("navigator.userAgent"));
await sleep(45000);
await look("YouTube in view", page);
await sleep(20000);
await look("YouTube in view, 20 s later", page);

open("https://example.com/");
await sleep(5000);
await look("in the background, 5 s", page);
await sleep(35000);
await look("in the background, 40 s", page);
await sleep(60000);
await look("in the background, 100 s", page);

const STORED = `JSON.stringify({ local: localStorage["yt-player-quality"], session: sessionStorage["yt-player-quality"], preferred: document.querySelector("#movie_player").getPreferredQuality?.() })`;
console.log("quality methods:", await page.run(`(() => { const all = []; const p = document.querySelector("#movie_player"); for (const k in p) if (/quality/i.test(k)) all.push(k); return all.join(" "); })()`));
console.log("stored before:", await page.run(STORED));
console.log("-- lowest quality", JSON.stringify(await page.run(`(() => { const p = document.querySelector("#movie_player"); p.setPlaybackQualityRange("tiny", "tiny"); return p.getPlaybackQuality(); })()`)));
await sleep(40000);
await look("lowest quality, 40 s", page);
console.log("stored after:", await page.run(STORED));
await sleep(60000);
await look("lowest quality, 100 s", page);

console.log("-- the rest of the page is taken out of the layout", await page.run(`(() => { const s = document.createElement("style"); s.id = "probe-hide"; s.textContent = "#below, #secondary, #masthead-container { display: none !important }"; document.head.append(s); return document.querySelectorAll("#below, #secondary").length; })()`));
await sleep(30000);
await look("page around the video hidden, 30 s", page);

console.log("-- memory pressure", JSON.stringify(await page.send("Memory.simulatePressureNotification", { level: "critical" })));
await sleep(5000);
await look("after memory pressure, 5 s", page);
await sleep(55000);
await look("after memory pressure, 60 s", page);

console.log("-- better quality again", await page.run(`(async () => {
  document.querySelector("#probe-hide")?.remove();
  const p = document.querySelector("#movie_player"), v = p.querySelector("video"), start = performance.now();
  p.setPlaybackQualityRange("auto", "auto");
  for (let i = 0; i < 80; i++) { await new Promise((d) => setTimeout(d, 250)); if (v.videoHeight > 200) return "after " + Math.round(performance.now() - start) + " ms: " + v.videoHeight; }
  return "still " + v.videoHeight + " after 20 s, " + p.getPlaybackQuality();
})()`));
await page.send("Page.bringToFront");
await sleep(3000);
await look("after the change back", page);

console.log("stored at the end:", await page.run(STORED));

// YouTube Music has a player of the same kind, if it plays without signing in.
await page.run("location.href = 'https://music.youtube.com/watch?v=kJQP7kiw5Fk'");
await sleep(20000);
console.log("YouTube Music:", JSON.stringify(await page.run(STATE)), await page.run(STORED));

// Pages that were left with a click, in the same tab.
await page.run("document.querySelector('#movie_player')?.stopVideo?.()");
page.close();
page = await connect("example.com");
before = null;
await look("before going from page to page");
for (const url of ["https://en.wikipedia.org/wiki/Web_browser", "https://arstechnica.com/", "https://www.bbc.com/news", "https://developer.mozilla.org/en-US/docs/Web/JavaScript", "https://github.com/rust-lang/rust"]) {
  await page.run(`location.href = ${JSON.stringify(url)}`);
  await sleep(9000);
  await look(`went to ${url}`);
}
await page.run("history.back()");
await sleep(4000);
console.log("back came from the cache:", await page.run(`location.href + " " + JSON.stringify(performance.getEntriesByType("navigation")[0]?.notRestoredReasons ?? "no reasons given") + " " + performance.getEntriesByType("navigation")[0]?.type`));
process.exit(0);
