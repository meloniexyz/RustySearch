const t0=Date.now(),sec=()=>((Date.now()-t0)/1000).toFixed(1);
const sleep=(ms)=>new Promise(d=>setTimeout(d,ms));
let page; for(let i=0;i<300&&!page;i++){try{page=(await(await fetch('http://127.0.0.1:9333/json')).json()).find(p=>p.type==='page'&&p.url.includes('youtube.com'))}catch{} await sleep(200)}
const opened=sec();
const ws=new WebSocket(page.webSocketDebuggerUrl);await new Promise(o=>ws.onopen=o);
let id=0;const wait=new Map();
ws.onmessage=({data})=>{const m=JSON.parse(data);wait.get(m.id)?.(m.result??m.error)};
const send=(method,params={})=>new Promise(d=>{wait.set(++id,d);ws.send(JSON.stringify({id,method,params}));setTimeout(()=>d({timeout:true}),8000)});
let v,n=0;
while(Date.now()-t0<100000){n++;
 for(let k=0;k<20;k++){v=(await send('Runtime.evaluate',{expression:"document.readyState==='complete'&&location.hostname==='www.youtube.com'?(Object.getOwnPropertyDescriptor(window,'ytInitialPlayerResponse')?.get?'getter':'none'):null",returnByValue:true})).result?.value; if(v)break; await sleep(200)}
 if(v==='getter')break; await sleep(500);await send('Page.reload');await sleep(500)}
console.log(`RESULT load=${process.argv[3]} start=${process.argv[2]} page opened at ${opened} s, script there: ${v} at ${sec()} s, after ${n} loads`);
const list=await(await fetch('http://127.0.0.1:9333/json')).json();
console.log(`RESULT load=${process.argv[3]} targets `+list.map(t=>t.type+':'+t.url.slice(0,60)).join(' | '));
process.exit(0);
