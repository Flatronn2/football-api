import test from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { WebSocketServer } from 'ws';
import { probe } from './probe.mjs';

for (const scenario of ['live_update','subscribed_no_update','provider_error','http_rejected']) {
  test(scenario, async t => {
    const server = new WebSocketServer({host:'127.0.0.1', port:0, verifyClient: ({req}, cb) => {
      cb(req.headers['x-api-key'] === 'test-only',401);
    }});
    t.after(() => server.close());
    await once(server, 'listening');
    server.on('connection', ws => {
      ws.send(JSON.stringify({type:'welcome', sport:'football'}));
      ws.on('message', data => {
        const {channel,action} = JSON.parse(data);
        assert.equal(action,'subscribe');
        if (scenario === 'provider_error') return ws.send('{"type":"error"}');
        ws.send(JSON.stringify({type:'subscribed',channel}));
        ws.send(JSON.stringify({type:'snapshot',channel,data:{}}));
        if (scenario === 'live_update') ws.send(JSON.stringify({type:'update',channel,data:{score:1}}));
      });
    });
    const result = await probe({url:'ws://127.0.0.1:'+server.address().port,
      key: scenario === 'http_rejected' ? '' : 'test-only', timeout:750});
    assert.equal(result.status,scenario);
    if (scenario === 'http_rejected') assert.equal(result.http,401);
    if (scenario === 'subscribed_no_update') assert.equal(result.snapshots,1);
  });
}
