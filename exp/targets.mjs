// Prints the targets over time, and asks an extension page about its scripts.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const base = "http://127.0.0.1:9333";
const t0 = Date.now(); let seen = ""; let asked = false;
async function ask(url, expression) {
  const s = new WebSocket(url); await new Promise((r, f) => { s.onopen = r; s.onerror = f; });
  s.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, returnByValue: true, awaitPromise: true } }));
  const answer = await Promise.race([new Promise((done) => { s.onmessage = ({ data }) => done(data); }), sleep(5000).then(() => "no answer in 5 s")]);
  s.close(); return answer.slice(0, 600);
}
while (Date.now() - t0 < 40000) {
  try {
    const list = await (await fetch(base + "/json")).json();
    const now = list.map((t) => `${t.type} ${t.url.slice(0, 90)}`).sort().join(" ; ");
    if (now !== seen) { seen = now; console.log(((Date.now() - t0) / 1000).toFixed(1), now); }
    const ext = list.find((t) => t.url.startsWith("chrome-extension://"));
    if (ext) {
      const answer = await ask(ext.webSocketDebuggerUrl, "(async () => JSON.stringify([document?.visibilityState, (await chrome.scripting.getRegisteredContentScripts()).map((s) => s.id)]))().catch(String)").catch(String);
      if (answer !== asked) { asked = answer; console.log(((Date.now() - t0) / 1000).toFixed(1), ext.type, answer); }
      if (ext.type === "service_worker") {
        const a = await ask(ext.webSocketDebuggerUrl, "(async () => JSON.stringify([Object.keys(chrome), (await chrome.scripting.getRegisteredContentScripts()).map((s) => s.id)]))().catch(String)").catch(String);
        console.log(((Date.now() - t0) / 1000).toFixed(1), "worker", a);
        if (!globalThis.opened) { globalThis.opened = true; const id = ext.url.split("/")[2]; const n = await (await fetch(`${base}/json/new?chrome-extension://${id}/manifest.json`, { method: "PUT" })).text(); console.log("new", n.slice(0, 300)); }
      }
    }
  } catch (e) { if (String(e) !== globalThis.last) { globalThis.last = String(e); console.log("error", String(e)); } }
  await sleep(300);
}
