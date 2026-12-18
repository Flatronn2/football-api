// Yalnızca uygulamanın sunucusunda çalıştırın. Node.js >= 22.19, npm install ws
import WebSocket from 'ws';
import { setTimeout as wait } from 'node:timers/promises';

function config() {
  const base = new URL(process.env.FOOTBALL_ORIGIN);
  const token = process.env.APP_TOKEN?.trim();
  const local = ['127.0.0.1', 'localhost'].includes(base.hostname);
  if (!(base.protocol === 'https:' || (local && base.protocol === 'http:')) ||
      base.pathname !== '/' || base.search || base.hash || base.username || base.password)
    throw Error('FOOTBALL_ORIGIN için güvenilir bir kök adres kullanın.');
  if (!token || token.length < 32) throw Error('APP_TOKEN eksik veya kısa.');
  return { base, headers: { Authorization: 'Bearer ' + token } };
}
function matchId(value) {
  if (!/^[1-9][0-9]{0,14}$/.test(String(value))) throw Error('Geçersiz maç numarası.');
  return String(value);
}
async function request(path) {
  const { base, headers } = config();
  const res = await fetch(base.origin + path, {
    headers, redirect: 'error', signal: AbortSignal.timeout(12000)
  });
  const body = await res.json().catch(() => null);
  if (!res.ok || body?.data == null) {
    throw Object.assign(Error('REST HTTP ' + res.status), {
      status: res.status, code: body?.error, retryAfter: res.headers.get('retry-after')
    });
  }
  return body; // { data, pagination? }
}
export const live = () => request('/v1/matches/live');
export function schedule(date, page = 1) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date) || !/^[1-9]\d{0,3}$/.test(String(page)))
    throw Error('Tarih veya sayfa biçimi geçersiz.');
  return request('/v1/matches?date=' + date + '&page=' + page);
}
export function match(id, section = '') {
  if (!['', 'events', 'lineups', 'players', 'referees', 'statistics'].includes(section))
    throw Error('Geçersiz maç bölümü.');
  return request('/v1/matches/' + matchId(id) + (section ? '/' + section : ''));
}

// Tek maçın skorunu birleştirir. Diğer bölümler ayrı tutulur.
export function mergeScore(previous, patch) {
  const id = patch.eventId ?? patch.id;
  if (id != null && previous.id != null && String(id) !== String(previous.id)) return previous;
  const out = { ...previous };
  for (const side of ['homeScore', 'awayScore']) {
    const score = patch[side + '.current'] ?? patch[side]?.current;
    if (typeof score === 'number') out[side] = { ...previous[side], current: score };
  }
  return out;
}

// id verilmezse genel akış açılır. Callback'ler senkron çalışır.
export function watch({ id, onMessage, onState = () => {} }) {
  const { base, headers } = config();
  base.protocol = base.protocol === 'https:' ? 'wss:' : 'ws:';
  base.pathname = '/v1/live' + (id == null ? '' : '/' + matchId(id));
  let socket, retry, stopped = false, failures = 0;
  function open() {
    if (stopped) return;
    const ws = socket = new WebSocket(base, {
      headers, followRedirects: false, handshakeTimeout: 12000
    });
    let pulse, http, stable, waiting = false;
    ws.on('open', () => {
      stable = setTimeout(() => { failures = 0; }, 30000);
      pulse = setInterval(() => {
        if (ws.readyState !== WebSocket.OPEN) return;
        if (waiting) return ws.terminate();
        waiting = true;
        ws.send('ping');
      }, 25000);
      onState('open');
    });
    ws.on('message', raw => {
      if (stopped) return;
      const text = raw.toString();
      if (text === 'pong') { waiting = false; return; }
      let frame;
      try { frame = JSON.parse(text); }
      catch { onState('invalid_json'); return; }
      onMessage(frame);
    });
    ws.on('unexpected-response', (req, res) => {
      http = res.statusCode;
      res.destroy();
      ws.terminate();
    });
    ws.on('error', () => onState('transport_error', http));
    ws.on('close', code => {
      clearInterval(pulse);
      clearTimeout(stable);
      if (stopped) return;
      if ([1000, 1008].includes(code) || (http >= 400 && http < 500) || failures >= 6) {
        stopped = true;
        onState('stopped', http ?? code);
        return;
      }
      const ms = Math.min(30000, 1000 * 2 ** failures++ + Math.random() * 500);
      retry = setTimeout(open, ms);
      onState('reconnecting', http ?? code);
    });
  }
  open();
  return () => {
    stopped = true;
    clearTimeout(retry);
    if (socket.readyState === WebSocket.CONNECTING) socket.terminate();
    else if (socket.readyState === WebSocket.OPEN) socket.close(1000);
  };
}

if (import.meta.main) {
  try {
    const id = process.argv[2];
    const { data } = await (id ? match(id) : live());
    console.log('REST OK', id ? data.id : data.length, id ? '' : 'canlı maç');
    if (!id && data[0]?.id) console.log('Örnek maç numarası', data[0].id);
    const stop = watch({
      id,
      onMessage: m => console.log(m.type, m.channel ?? m.channels),
      onState: (state, code) => console.log(state, code ?? '')
    });
    process.once('SIGINT', () => { stop(); process.exitCode = 0; });
    const end = new AbortController();
    process.once('SIGINT', () => end.abort());
    await wait(30000, undefined, { signal: end.signal }).catch(() => {});
    stop();
  } catch (e) {
    console.error('Kontrol başarısız', e.status ?? e.name, e.code ?? '');
    process.exitCode = 1;
  }
}
