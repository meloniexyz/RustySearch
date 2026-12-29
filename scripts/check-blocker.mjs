// Looks into a running WebView2 page on YouTube, and checks that ads are blocked there.
//
// YouTube asks GitHub's machines to sign in before it plays a video, so this cannot watch an ad go
// missing. It checks both things that remove one: the request to an ad host, and the ad list that
// YouTube puts in its player data. It also checks that crates/webview2/src/youtube.js ran.
const [port, wanted] = [process.argv[2], process.argv[3] === "on"];
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function findPage() {
  for (let attempt = 0; attempt < 60; attempt++) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const page = pages.find((page) => page.type === "page" && page.url.includes("youtube.com"));
      if (page) return page;
    } catch {
      // Not listening yet.
    }
    await sleep(500);
  }
  throw new Error("YouTube never opened");
}

const socket = new WebSocket((await findPage()).webSocketDebuggerUrl);
await new Promise((open, fail) => {
  socket.onopen = open;
  socket.onerror = fail;
});
// One question at a time, so every message is the answer to the last one.
function evaluate(expression) {
  const params = { expression, returnByValue: true, awaitPromise: true };
  socket.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params }));
  return new Promise((done) => {
    socket.onmessage = ({ data }) => done(JSON.parse(data).result?.result?.value);
  });
}

// One rule of the ad blocker blocks made-up video addresses by their expiry time. It has to let the times of
// real ones through, also those of the coming year, as nobody may look at that rule again before then.
const expiries = [0, 30, 90, 365].map((days) => Math.floor(Date.now() / 1000) + days * 86400);

// The ad list may only be put there once the page has loaded. Before that, the ad blocker's script
// would find it, and watch this one instead of the one that YouTube sets.
const look = `(async () => {
  if (!location.hostname.endsWith("youtube.com") || document.readyState !== "complete") return null;
  const reach = (url) => fetch(url, { mode: "no-cors" }).then(() => true, () => false);
  window.ytInitialPlayerResponse = { adPlacements: [1], playerAds: [1], adSlots: [1] };
  return {
    page: location.href,
    adHost: await reach("https://googleads.g.doubleclick.net/pagead/id"),
    madeUpVideo: await reach("https://redirector.googlevideo.com/videoplayback?expire=4802073498&id=1"),
    videos: (await Promise.all(${JSON.stringify(expiries)}.map((time) => reach("https://redirector.googlevideo.com/videoplayback?expire=" + time + "&id=1")))).join(" "),
    otherHost: await reach("https://www.youtube.com/robots.txt"),
    adPlacements: window.ytInitialPlayerResponse.adPlacements?.length ?? 0,
    hidesAv1: localStorage.getItem("rustysearch-hide-av1"),
  };
})()`;

let last = null;
for (let second = 0; second < 30; second++) {
  last = await evaluate(look);
  const videos = last && last.otherHost && !last.videos.includes("false");
  const blocked = videos && !last.adHost && !last.madeUpVideo && last.adPlacements === 0;
  const open = videos && last.madeUpVideo && last.adHost && last.adPlacements === 1;
  if ((wanted ? blocked : open) && last.hidesAv1) {
    console.log(`Ad blocking is ${wanted ? "on" : "off"} on YouTube:`, last);
    process.exit(0);
  }
  await sleep(1000);
}
console.log(`Ad blocking should be ${wanted ? "on" : "off"}, but:`, last);
process.exit(1);
