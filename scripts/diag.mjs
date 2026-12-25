const sleep=(ms)=>new Promise(d=>setTimeout(d,ms));
let page; for(let i=0;i<80&&!page;i++){try{page=(await(await fetch('http://127.0.0.1:9333/json')).json()).find(p=>p.type==='page'&&p.url.includes('youtube.com'))}catch{} await sleep(400)}
const ws=new WebSocket(page.webSocketDebuggerUrl);await new Promise(o=>ws.onopen=o);
let id=0;const wait=new Map();let scripts=[],ctx=[];
ws.onmessage=({data})=>{const m=JSON.parse(data);if(m.id){wait.get(m.id)?.(m.result??m.error);return}
 if(m.method==='Debugger.scriptParsed'&&m.params.url.startsWith('chrome-extension'))scripts.push(m.params.url.split('/').slice(3).join('/').replace('rulesets/scripting/',''));
 if(m.method==='Runtime.executionContextCreated')ctx.push(m.params.context.name||'main');
 if(m.method==='Runtime.executionContextsCleared'){ctx=[];scripts=[]}};
const send=(method,params={})=>new Promise(d=>{wait.set(++id,d);ws.send(JSON.stringify({id,method,params}));setTimeout(()=>d({timeout:true}),8000)});
const look=`(()=>{const d=Object.getOwnPropertyDescriptor(window,'ytInitialPlayerResponse');const before=d?(d.get?'getter':('value:'+typeof d.value+(d.configurable?'':' fixed'))):'none';
window.ytInitialPlayerResponse={adPlacements:[1]};const html=document.documentElement.outerHTML;
return {url:location.href,ready:document.readyState,title:document.title,before,ads:window.ytInitialPlayerResponse.adPlacements?.length??0,inHtml:html.split('ytInitialPlayerResponse').length-1,size:html.length,nav:performance.getEntriesByType('navigation')[0]?.type,sw:!!navigator.serviceWorker?.controller,tt:!!window.trustedTypes,proc:performance.timeOrigin|0}})()`;
const early=process.argv[4]==='early';
if(early){for(let k=0;k<3;k++){const v=(await send('Runtime.evaluate',{expression:look,returnByValue:true})).result?.value;console.log('RESULT start='+process.argv[3]+' early '+(v?.ads===0?'blocked':'ads')+' '+JSON.stringify(v));await sleep(1000)}}
await send('Runtime.enable');await send('Debugger.enable');
for(let r=0;r<Number(process.argv[2]);r++){
 await sleep(early&&!r?0:Number(process.argv[5]));
 const v=(await send('Runtime.evaluate',{expression:look,returnByValue:true})).result?.value;
 console.log('RESULT start='+process.argv[3]+' visit='+r+' '+(v?.ads===0?'BLOCKED':'ADS')+' '+JSON.stringify(v)+' ctx='+ctx.length+':'+[...new Set(ctx)].join(',')+' scripts='+scripts.join(','));
 await send('Page.reload');
}
process.exit(0);
