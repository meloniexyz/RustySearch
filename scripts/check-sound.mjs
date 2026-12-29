// Plays a YouTube video, very quietly, and looks at what it costs in view, while its tab is hidden, and when
// someone comes back to it.
//   node check-sound.mjs 9333 <process id> <rustysearch.exe>
import { execFileSync, spawn } from "node:child_process";
const [port, id, program] = process.argv.slice(2);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function connect(match) {
  for (let attempt = 0; attempt < 120; attempt++) {
    const pages = await fetch(`http://127.0.0.1:${port}/json`).then((answer) => answer.json()).catch(() => []);
    const page = pages.find((page) => page.type === "page" && page.url.includes(match));
    if (page) {
      const socket = new WebSocket(page.webSocketDebuggerUrl);
      await new Promise((open, fail) => {
        socket.onopen = open;
        socket.onerror = fail;
      });
      const waiting = new Map();
      let next = 1;
      socket.onmessage = ({ data }) => {
        const { id, result } = JSON.parse(data);
        waiting.get(id)?.(result);
      };
      return async (expression) => {
        const id = next++;
        const params = { expression, returnByValue: true, awaitPromise: true, userGesture: true };
        socket.send(JSON.stringify({ id, method: "Runtime.evaluate", params }));
        const answer = await Promise.race([new Promise((done) => waiting.set(id, done)), sleep(30000)]);
        return answer?.result?.value ?? answer?.exceptionDetails?.exception?.description;
      };
    }
    await sleep(500);
  }
  throw new Error(`no page with ${match} opened`);
}

const LOOK = `(() => {
  const player = document.getElementById("movie_player"), video = player.querySelector("video");
  const before = window.lastLook, now = { at: performance.now(), time: video.currentTime, frames: video.getVideoPlaybackQuality().totalVideoFrames };
  window.lastLook = now;
  if (!window.stops) { window.stops = []; video.addEventListener("waiting", () => window.stops.push(Math.round(performance.now()))); }
  const { buffered } = video;
  return {
    seen: document.visibilityState, paused: video.paused, ad: player.matches(".ad-showing"), height: video.videoHeight, wanted: player.getPreferredQuality?.(),
    speed: before && +(((now.time - before.time) * 1000) / (now.at - before.at)).toFixed(3), framesPerSecond: before && Math.round(((now.frames - before.frames) * 1000) / (now.at - before.at)),
    stops: window.stops.length, secondsAhead: buffered.length ? Math.round(buffered.end(buffered.length - 1) - video.currentTime) : 0,
    remembered: localStorage.getItem("yt-player-quality"),
  };
})()`;
const memory = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", `${import.meta.dirname}\\list-memory.ps1`, "-Id", id];
let before = null;
async function look(what, page) {
  const list = JSON.parse(execFileSync("powershell", memory, { encoding: "utf8" }));
  const sum = (key) => list.reduce((all, process) => all + process[key], 0);
  const now = { time: Date.now(), cpu: sum("cpu") };
  const load = before && Math.round((1e5 * (now.cpu - before.cpu)) / (now.time - before.time));
  before = now;
  console.log(`${what}: ${Math.round(sum("used"))} MB, ${Math.round(sum("committed"))} reserved, ${load}% of a core`);
  console.log(`  ${list.map(({ kind, used }) => `${kind} ${Math.round(used)}`).join(", ")}`);
  console.log(`  ${JSON.stringify(await page(LOOK))}`);
}

const VIDEO = "https://www.youtube.com/watch?v=kJQP7kiw5Fk";
await connect("example.com");
spawn(program, ["--engine", "webview2", VIDEO], { stdio: "ignore" });
const page = await connect("youtube.com");
// So quiet that nobody hears it, but still sound.
const started = await page(`(async () => {
  for (let attempt = 0; attempt < 60; attempt++) {
    const player = document.getElementById("movie_player");
    if (player?.playVideo) {
      player.unMute();
      player.setVolume(1);
      if (player.getPlayerState() === 1 && !player.matches(".ad-showing")) {
        player.setLoop?.(true);
        player.setPlaybackQualityRange("hd1080", "hd1080");
        return "plays";
      }
      player.playVideo();
    }
    await new Promise((done) => setTimeout(done, 500));
  }
  return "did not start: " + (document.querySelector("yt-playability-error-supported-renderers, .ytp-error")?.innerText ?? document.title);
})()`);
console.log(started);
if (started !== "plays") process.exit(1);
await sleep(30000);
await look("in view", page);
await sleep(20000);
await look("in view, 20 s later", page);

spawn(program, ["--engine", "webview2", "https://example.org/"], { stdio: "ignore" });
const front = await connect("example.org");
for (const seconds of [5, 40, 90, 150, 270]) {
  await sleep(seconds * 1000 - (globalThis.passed ?? 0));
  globalThis.passed = seconds * 1000;
  await look(`hidden for ${seconds} s`, page);
}

// Closing the tab in front brings the video back.
await page(`window.back = new Promise((done) => document.addEventListener("visibilitychange", async () => {
  const video = document.querySelector("#movie_player video"), start = performance.now(), time = video.currentTime, stops = window.stops.length;
  for (let attempt = 0; attempt < 100 && video.videoHeight < 700; attempt++) await new Promise((next) => setTimeout(next, 100));
  done({ sharpAfterMs: Math.round(performance.now() - start), height: video.videoHeight, moved: +(video.currentTime - time).toFixed(1), stops: window.stops.length - stops });
}, { once: true })), 0`);
front("window.close()");
console.log("back in view:", JSON.stringify(await page("window.back")));
await sleep(15000);
await look("back in view, 15 s", page);
process.exit(0);
