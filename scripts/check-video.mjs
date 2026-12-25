// Looks into a running WebView2 page and checks that its video moves forward.
const port = process.argv[2];
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function findPage() {
  for (let attempt = 0; attempt < 60; attempt++) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const page = pages.find((page) => page.type === "page" && page.url.startsWith("http"));
      if (page) return page;
    } catch {
      // Not listening yet.
    }
    await sleep(1000);
  }
  throw new Error("the page never opened");
}

const page = await findPage();
const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((open, fail) => {
  socket.onopen = open;
  socket.onerror = fail;
});
const waiting = new Map();
let next = 1;
socket.onmessage = ({ data }) => {
  const message = JSON.parse(data);
  waiting.get(message.id)?.(message.result);
};
async function evaluate(expression) {
  const id = next++;
  const reply = new Promise((done) => waiting.set(id, done));
  const params = { expression, returnByValue: true, awaitPromise: true, userGesture: true };
  socket.send(JSON.stringify({ id, method: "Runtime.evaluate", params }));
  return (await reply)?.result?.value;
}

const look = `(() => {
  const video = document.querySelector("video");
  if (video?.paused) video.play().catch(() => {});
  return {
    title: document.title,
    time: video?.currentTime ?? null,
    size: video ? video.videoWidth + "x" + video.videoHeight : null,
    message: document.querySelector("yt-playability-error-supported-renderers, .ytp-error")?.innerText ?? null,
  };
})()`;

let first = null;
let last = null;
for (let second = 0; second < 60; second++) {
  last = await evaluate(look);
  if (last?.time > 0) first ??= last.time;
  if (first !== null && last.time > first + 5) {
    console.log("The video plays:", last);
    process.exit(0);
  }
  await sleep(1000);
}
console.log("The video did not play:", last);
process.exit(1);
