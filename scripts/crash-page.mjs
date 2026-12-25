// Makes the page of a running WebView2 crash, the way a faulty site would.
const pages = await (await fetch(`http://127.0.0.1:${process.argv[2]}/json`)).json();
const socket = new WebSocket(pages.find((page) => page.type === "page").webSocketDebuggerUrl);
await new Promise((open, fail) => {
  socket.onopen = open;
  socket.onerror = fail;
});
socket.send(JSON.stringify({ id: 1, method: "Page.crash" }));
await new Promise((done) => setTimeout(done, 1000));
process.exit(0);
