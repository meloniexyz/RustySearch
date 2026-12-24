const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let page;
for (let i = 0; i < 60 && !page; i++) { try { page = (await (await fetch("http://127.0.0.1:9333/json")).json()).find((p) => p.type === "page" && p.url.startsWith("https")); } catch {} await sleep(500); }
console.log("page", page?.url);
await sleep(2000);
const s = new WebSocket(page.webSocketDebuggerUrl); await new Promise((r) => (s.onopen = r));
s.send(JSON.stringify({ id: 1, method: "Page.crash" })); await sleep(3000);
try { console.log("after", (await (await fetch("http://127.0.0.1:9333/json")).json()).map((p) => p.type + " " + p.url).join(" ; ")); } catch (e) { console.log("after", String(e)); }
process.exit(0);
