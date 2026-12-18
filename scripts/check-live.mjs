import { Miniflare, convertV4MiniflareOptions } from 'miniflare';
import { setTimeout as sleep } from 'node:timers/promises';

const {SPORTS_API_KEY, APP_TOKEN}=process.env;
const id=process.argv[2];
const reportOnly=process.argv[3]==='--report';
let closing=false;
if (!SPORTS_API_KEY || !APP_TOKEN || !/^[1-9]\d{0,14}$/.test(id??'')) {
  throw Error('SPORTS_API_KEY, APP_TOKEN ve bir maç kimliği gerekiyor.');
}
const mf=new Miniflare(convertV4MiniflareOptions({
  name:'football',host:'127.0.0.1',port:0,compatibilityDate:'2026-10-01',
  modules:[{type:'ESModule',path:'build/index.js'},{type:'CompiledWasm',path:'build/index_bg.wasm'}],
  bindings:{APP_TOKEN, SPORTS_API_KEY},durableObjects:{HUB:{className:'MatchHub',useSQLite:true}}
}));
const peers=[];
const events=new Map();
try{
  const call=(path,headers={})=>mf.dispatchFetch('https://local.test'+path,{headers:{Authorization:'Bearer '+APP_TOKEN,...headers}});
  for (const path of reportOnly ? [] : ['/v1/live','/v1/live/'+id]) {
    const r=await call(path,{Upgrade:'websocket'});
    if (r.status!==101) throw Error('WebSocket HTTP '+r.status);
    const ws=r.webSocket;
    ws.addEventListener('message',({data})=>{
      const m=JSON.parse(data);
      const item=m.channel+' '+m.type;
      if(m.channel)events.set(item,(events.get(item)??0)+1);
    });
    ws.addEventListener('close',m=>{if(!closing && m.code!==1000) console.warn('WS closed',m.code);});
    ws.accept();
    peers.push(ws);
  }
  const sections=reportOnly?['','/referees','/lineups','/statistics','/events','/players']:['','/referees'];
  for (const section of sections) {
    const path='/v1/matches/'+id+section;
    const res=await call(path);
    const json=await res.json();
    const d=json.data;
    const info=Array.isArray(d)?{items:d.length}:d?.home?{
      home:d.home.players?.length, away:d.away.players?.length, confirmed:d.confirmed,
      withStats:d.home.players?.filter(p=>Object.keys(p.statistics??{}).length>0).length
    }:Object.keys(d??{});
    console.log(path,res.status,info);
    if(!res.ok) process.exitCode=1;
  }
  if(!reportOnly){
  for(let n=0;n<50;n++){
    if(events.has('live-scores update') && ['incidents','lineups','stats'].every(c=>
      ['snapshot','update'].some(type=>events.has('match:'+id+':'+c+' '+type)))) break;
    await sleep(500);
  }
  console.log(Object.fromEntries(events));
  if(!events.has('live-scores update')||[...events.keys()].some(k=>/error|unavailable/.test(k))||!['incidents','stats','lineups'].every(c=>['snapshot','update'].some(type=>events.has('match:'+id+':'+c+' '+type)))) process.exitCode=2;
  }
} finally {
  closing=true;
  for(const ws of peers) {try{ws.close(1000);} catch{}}
  if(peers.length) await sleep(200);
  await mf.dispose();
}
