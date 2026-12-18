import { Miniflare, convertV4MiniflareOptions } from 'miniflare';
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

// Synthetic upstream is isolated in a second workerd module. No real secrets or requests.
const fake = `
export default {async fetch(req,env){
  return env.TEST.getByName("fake").fetch(req);
}};
export class Upstream {
 sockets=new Set(); opened=0; subscriptions=0; rest=0;
 async fetch(req){
 const sockets=this.sockets;
 const path=new URL(req.url).pathname;
 if (path==='/counts') return Response.json({opened:this.opened, subscriptions:this.subscriptions, rest:this.rest, active:sockets.size});
 if (path==='/send'){
   for (const s of sockets) s.send(JSON.stringify({channel:"match:7", type:"update",data:{eventId:7,"homeScore.current":2,secret:"private"}}));
   return new Response('ok');
 }
 if (req.headers.get('x-api-key')!=='local-test' || req.headers.has('Authorization')) return new Response('bad key',{status:401});
 if (path==='/v2/football/ws'){
    const [client,server]=Object.values(new WebSocketPair());
    server.accept();
    sockets.add(server); this.opened++;
    server.addEventListener('message',e=>{
      const {channel,action}=JSON.parse(e.data);
      if(action==='subscribe'){
        this.subscriptions++;
        server.send(JSON.stringify({type:"subscribed",channel}));
      }
    });
    server.addEventListener('close',()=>sockets.delete(server));
    server.send(JSON.stringify({type:"welcome",sport:"football"}));
    return new Response(null,{status:101,webSocket:client});
 }
 if (path==='/v2/football/match/42') return new Response('busy',{status:429,headers:{'Retry-After':'61'}});
 if (path!=='/v2/football/match/7') return new Response('missing',{status:404});
 this.rest++;
 await new Promise(resolve=>setTimeout(resolve,150));
 return Response.json({success:true,match:{id:7,homeTeam:{name:"Test",logo:"private"},awayTeam:{name:"Other"}}});
}}`;

const token='local-only-'.repeat(4);
const date='2026-10-01';
const mf=new Miniflare(convertV4MiniflareOptions({
  host:'127.0.0.1',port:0,workers:[
    {name:'football', compatibilityDate:date,
     modules:[{type:'ESModule',path:'build/index.js'},{type:'CompiledWasm',path:'build/index_bg.wasm'}],
     bindings:{APP_TOKEN:token,SPORTS_API_KEY:'local-test'},
     durableObjects:{HUB:{className:'MatchHub',useSQLite:true}},outboundService:'mock'},
    {name:'mock',compatibilityDate:date,modules:true,script:fake,durableObjects:{TEST:{className:'Upstream',useSQLite:true}}}
  ]
}));
const call=(path,headers={Authorization:'Bearer '+token})=>mf.dispatchFetch('https://local.test'+path,{headers});
async function until(condition,desc){
  for(let i=0;i<120;i++){
    if(await condition())return;
    await sleep(40);
  }
  throw Error('Timeout: '+desc);
}
try{
  const mock=await mf.getWorker('mock');
  const counts=async()=> (await mock.fetch('https://mock/counts')).json();
  assert.equal((await call('/health',{})).status,200);
  assert.equal((await call('/v1/matches/7',{})).status,401);
  assert.equal((await call('/v1/matches/7?url=other')).status,404);
  const answers=await Promise.all(Array.from({length:8},()=>call('/v1/matches/7')));
  for(const r of answers){
    const raw=await r.text();
    assert.equal(r.status,200,raw.slice(0,200));
    assert.match(r.headers.get('Cache-Control'),/no-store/);
    assert.equal(JSON.parse(raw).data.id,7);
    assert.ok(!raw.includes('private'));
  }
  assert.equal((await counts()).rest,1);
  await call('/v1/matches/7');
  assert.equal((await counts()).rest,2);
  const busy=await call('/v1/matches/42');
  assert.equal(busy.status,429);
  assert.equal(busy.headers.get('retry-after'),'61');
  console.log('REST: authentication, route validation, projection, 8 concurrent calls -> 1, no cache, 429 OK');
  const peers=[];
  const seen=new Set();
  for(let index=0;index<100;index++){
    const r=await call('/v1/live/7',{Authorization:'Bearer '+token,Upgrade:'websocket'});
    assert.equal(r.status,101);
    const ws=r.webSocket;
    ws.addEventListener('message',({data})=>{
      const m=JSON.parse(data);
      if(m.type==='update' && m.data['homeScore.current']===2 && !data.includes('private')) seen.add(index);
    });
    ws.accept();
    peers.push(ws);
  }
  await until(async()=> (await counts()).subscriptions===4,'four channels');
  assert.equal((await counts()).opened,1);
  await mock.fetch('https://mock/send');
  await until(()=>seen.size===100,'fan-out');
  for(const peer of peers) peer.close(1000);
  await until(async()=> (await counts()).active===0,'idle shutdown');
  console.log('WS: 100 clients, 1 upstream, 4 subscriptions, 100 deliveries, 0 idle sockets OK');
} finally {await mf.dispose();}
