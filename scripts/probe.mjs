import WebSocket from 'ws';
import { pathToFileURL } from 'node:url';

const provider = 'wss://api.sportsapipro.com/v2/football/ws';

// Never print frames, error bodies, headers or URLs containing credentials.
export function probe({key, match, url = provider, timeout = 25000}) {
  const wanted = new Set(match
    ? ['match:' + match, ...['incidents','stats','lineups'].map(x => 'match:' + match + ':' + x)]
    : ['live-scores']);
  return new Promise((resolve) => {
    const result = {http: null, welcome: false, subscribed: [], snapshots: 0, updates: 0, received: {}};
    const ws = new WebSocket(url, {
      followRedirects: false, handshakeTimeout: 10000, maxPayload: 8*1024*1024,
      headers: {'x-sport': 'football', ...(key ? {'x-api-key': key} : {})}
    });
    let done = false;
    const timer = setTimeout(() => finish(wanted.size === result.subscribed.length
      ? (result.updates ? 'partial_live_update' : 'subscribed_no_update') : 'timeout'), timeout);
    function finish(status) {
      if (done) return;
      done = true;
      clearTimeout(timer);
      ws.terminate();
      resolve({...result, status});
    }
    ws.on('unexpected-response', (_, response) => {
      result.http = response.statusCode;
      response.resume();
      finish('http_rejected');
    });
    ws.on('open', () => { result.http = 101; });
    ws.on('message', bytes => {
      let msg;
      try { msg = JSON.parse(bytes); } catch { return finish('malformed'); }
      if (!msg || msg.type === 'error') return finish('provider_error');
      if (msg.type === 'welcome' && !result.welcome) {
        if (msg.sport !== 'football') return finish('wrong_sport');
        result.welcome = true;
        for (const channel of wanted) ws.send(JSON.stringify({action:'subscribe', channel}));
      }
      if (!result.welcome || !wanted.has(msg.channel)) return;
      if (msg.type === 'subscribed' && !result.subscribed.includes(msg.channel)) {
        result.subscribed.push(msg.channel);
      }
      if (['snapshot','update'].includes(msg.type) && msg.data != null) {
        result.received[msg.channel]=(result.received[msg.channel] ?? 0)+1;
      }
      if (msg.type === 'snapshot' && msg.data != null) result.snapshots++;
      if (msg.type === 'update' && msg.data != null) result.updates++;
      if (result.subscribed.length === wanted.size && result.updates && (!match || Object.keys(result.received).length === wanted.size)) finish('live_update');
    });
    ws.on('error', () => finish('network_error'));
    ws.on('close', () => finish('closed'));
  });
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const match = process.argv[2];
  if (match && !/^[1-9]\d{0,14}$/.test(match)) throw Error('Geçersiz maç kimliği');
  const key = process.env.SPORTS_API_KEY?.trim();
  const result = await probe({key, match});
  console.log(JSON.stringify({keyProvided: !!key, ...result}, null, 2));
  process.exitCode = result.status === 'live_update' ? 0 :
                    ['partial_live_update','subscribed_no_update'].includes(result.status) ? 2 : 1;
}
