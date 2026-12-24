const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let page;
for (let i = 0; i < 60 && !page; i++) {
  try { page = (await (await fetch("http://127.0.0.1:9333/json")).json()).find((p) => p.type === "page" && p.url.includes("Speedometer")); } catch {}
  await sleep(500);
}
if (!page) { console.log("no page"); process.exit(0); }
const s = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => (s.onopen = r));
let id = 0;
const ev = (expression) => new Promise((done) => { const n = ++id; const f = ({ data }) => { const m = JSON.parse(data); if (m.id === n) { s.removeEventListener("message", f); done(m.result?.result?.value); } }; s.addEventListener("message", f); s.send(JSON.stringify({ id: n, method: "Runtime.evaluate", params: { expression, returnByValue: true } })); });
for (let i = 0; i < 100; i++) {
  await sleep(2000);
  const v = await ev("(document.querySelector('#result-number')?.textContent ?? '') + ' ' + (document.querySelector('#confidence-number')?.textContent ?? '')");
  if (v && v.trim()) { console.log(v, i * 2 + "s"); process.exit(0); }
}
console.log("no score", await ev("location.href + document.body.innerText.slice(0,200)")); process.exit(0);
