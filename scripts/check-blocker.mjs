// Looks into a running WebView2 page on YouTube, and checks that ads are blocked there.
//
// YouTube asks GitHub's machines to sign in before it plays a video, so this cannot watch an ad go
// missing. It checks both things that remove one: the request to an ad host, and the ad list that
// YouTube puts in its player data.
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
let next = 1;
function evaluate(expression) {
  const id = next++;
  const params = { expression, returnByValue: true, awaitPromise: true };
  socket.send(JSON.stringify({ id, method: "Runtime.evaluate", params }));
  return new Promise((done) =>
    socket.addEventListener("message", ({ data }) => {
      const message = JSON.parse(data);
      if (message.id === id) done(message.result?.result?.value);
    }),
  );
}

const look = `(async () => {
  const reach = (url) => fetch(url, { mode: "no-cors" }).then(() => true, () => false);
  window.ytInitialPlayerResponse = { adPlacements: [1], playerAds: [1], adSlots: [1] };
  return {
    page: location.href,
    adHost: await reach("https://googleads.g.doubleclick.net/pagead/id"),
    otherHost: await reach("https://www.youtube.com/robots.txt"),
    adPlacements: window.ytInitialPlayerResponse.adPlacements?.length ?? 0,
  };
})()`;

let last = null;
for (let second = 0; second < 30; second++) {
  last = await evaluate(look);
  const blocked = last && last.otherHost && !last.adHost && last.adPlacements === 0;
  const open = last && last.otherHost && last.adHost && last.adPlacements === 1;
  if (wanted ? blocked : open) {
    console.log(`Ad blocking is ${wanted ? "on" : "off"} on YouTube:`, last);
    process.exit(0);
  }
  await sleep(1000);
}
console.log(`Ad blocking should be ${wanted ? "on" : "off"}, but:`, last);
process.exit(1);
