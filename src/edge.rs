use crate::{Route, authorized, route, update, view};
use futures_util::{
    FutureExt, StreamExt,
    future::{Either, LocalBoxFuture, Shared, select},
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};
use worker::{wasm_bindgen_futures::spawn_local, *};

const UPSTREAM: &str = "https://api.sportsapipro.com/v2/football";

fn reply(status: u16, body: &Value) -> Result<Response> {
    let mut response = Response::from_json(body)?.with_status(status);
    response
        .headers_mut()
        .set("Cache-Control", "private, no-store")?;
    Ok(response)
}
fn fail(status: u16, code: &str) -> Result<Response> {
    reply(status, &json!({"error":code}))
}

#[event(fetch)]
pub async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    if req.method() != Method::Get {
        return fail(405, "get_only");
    }
    if req.path() == "/health" {
        return reply(200, &json!({"status":"ok"}));
    }
    let token = env
        .secret("APP_TOKEN")
        .map(|s| s.to_string())
        .unwrap_or_default();
    if token.len() < 32 {
        return fail(503, "app_not_configured");
    }
    if !authorized(
        &token,
        &req.headers().get("authorization")?.unwrap_or_default(),
    ) {
        return fail(401, "unauthorized");
    }
    if route(&req.path(), req.url()?.query().unwrap_or_default()).is_none() {
        return fail(404, "invalid_route");
    }
    env.durable_object("HUB")?
        .get_by_name("football-v2")?
        .fetch_with_request(req)
        .await
}

fn upstream(path: &str, key: &str, socket: bool) -> Result<Request> {
    let mut init = RequestInit::new();
    init.with_redirect(RequestRedirect::Manual);
    if !socket {
        init.with_cache(CacheMode::NoStore);
    }
    let mut r = Request::new_with_init(&format!("{UPSTREAM}/{path}"), &init)?;
    r.headers_mut()?.set("x-api-key", key)?;
    if socket {
        r.headers_mut()?.set("Upgrade", "websocket")?;
        r.headers_mut()?.set("x-sport", "football")?;
    }
    Ok(r)
}

#[derive(Clone)]
struct Answer(u16, Rc<Value>, Option<String>);
fn problem(code: u16, msg: &str) -> Answer {
    Answer(code, Rc::new(json!({"error":msg})), None)
}

async fn rest(req: Request, section: &str) -> Result<Answer> {
    let mut res = Fetch::Request(req).send().await?;
    match res.status_code() {
        429 => {
            return Ok(Answer(
                429,
                Rc::new(json!({"error":"source_quota"})),
                res.headers().get("retry-after")?,
            ));
        }
        404 => return Ok(problem(404, "not_found")),
        200 => {}
        _ => return Ok(problem(502, "source_failed")),
    }
    let body: Value = res.json().await?;
    let Some(filtered) = view(section, &body) else {
        return Ok(problem(502, "unknown_source_format"));
    };
    let mut response = json!({"data":filtered});
    if let (Some(page), Some(total)) = (body["page"].as_u64(), body["totalPages"].as_u64()) {
        response["pagination"] = json!({"page":page,"totalPages":total});
    }
    Ok(Answer(200, Rc::new(response), None))
}

type InFlight = Shared<LocalBoxFuture<'static, Answer>>;
#[durable_object]
pub struct MatchHub {
    env: Env,
    room: Rc<RefCell<Room>>,
    pending: RefCell<HashMap<String, InFlight>>,
}

impl DurableObject for MatchHub {
    fn new(_state: State, env: Env) -> Self {
        Self {
            env,
            room: Default::default(),
            pending: Default::default(),
        }
    }
    async fn fetch(&self, req: Request) -> Result<Response> {
        let key = self
            .env
            .secret("SPORTS_API_KEY")
            .map(|s| s.to_string())
            .unwrap_or_default();
        if key.trim().is_empty() {
            return fail(503, "source_not_configured");
        }
        match route(&req.path(), req.url()?.query().unwrap_or_default()) {
            None => fail(404, "invalid_route"),
            Some(Route::Rest { path, section }) => {
                // The shared future exists only while its fetch is in progress.
                let name = format!("{section}:{path}");
                let call = self
                    .pending
                    .borrow_mut()
                    .entry(name.clone())
                    .or_insert_with(|| {
                        async move {
                            let Ok(request) = upstream(&path, &key, false) else {
                                return problem(502, "bad_configuration");
                            };
                            match select(
                                Box::pin(rest(request, section)),
                                Box::pin(Delay::from(Duration::from_secs(9))),
                            )
                            .await
                            {
                                Either::Left((Ok(result), _)) => result,
                                Either::Left((Err(_), _)) => problem(502, "source_failed"),
                                Either::Right(_) => problem(504, "source_timeout"),
                            }
                        }
                        .boxed_local()
                        .shared()
                    })
                    .clone();
                let Answer(status, body, wait) = call.clone().await;
                let mut pending = self.pending.borrow_mut();
                if pending.get(&name).is_some_and(|p| p.ptr_eq(&call)) {
                    pending.remove(&name);
                }
                let mut res = reply(status, &body)?;
                if let Some(seconds) = wait.and_then(|s| s.parse::<u32>().ok()) {
                    res.headers_mut().set("Retry-After", &seconds.to_string())?;
                }
                Ok(res)
            }
            Some(Route::Live(channels)) => {
                if !req
                    .headers()
                    .get("upgrade")?
                    .is_some_and(|s| s.eq_ignore_ascii_case("websocket"))
                {
                    return fail(426, "websocket_required");
                }
                let WebSocketPair { client, server } = WebSocketPair::new()?;
                server.accept()?;
                let room = self.room.clone();
                let id = room.borrow_mut().join(server.clone(), channels);
                if room.borrow().clients.len() == 1 {
                    let r = room.clone();
                    let generation = r.borrow().generation;
                    spawn_local(async move {
                        let _ = listen(r.clone(), generation, key).await;
                        let mut state = r.borrow_mut();
                        if state.generation == generation {
                            state.disconnect();
                        }
                    });
                }
                spawn_local(async move {
                    if let Ok(mut events) = server.events() {
                        while let Some(Ok(WebsocketEvent::Message(msg))) = events.next().await {
                            if msg.text().as_deref() == Some("ping") {
                                if server.send_with_str("pong").is_err() {
                                    break;
                                }
                            } else {
                                let _ = server.close(Some(1008), Some("read only"));
                                break;
                            }
                        }
                    }
                    room.borrow_mut().leave(id);
                });
                Response::from_websocket(client)
            }
        }
    }
}

#[derive(Default)]
struct Room {
    generation: u64,
    next: u64,
    clients: HashMap<u64, (WebSocket, Vec<String>)>,
    source: Option<WebSocket>,
    active: HashSet<String>,
}
impl Room {
    fn join(&mut self, client: WebSocket, channels: Vec<String>) -> u64 {
        self.next += 1;
        let _ = client.send(&json!({"type":"connected","channels":channels}));
        self.clients.insert(self.next, (client, channels));
        self.sync();
        self.next
    }
    fn leave(&mut self, id: u64) {
        self.clients.remove(&id);
        if self.clients.is_empty() {
            self.disconnect();
        } else {
            self.sync();
        }
    }
    fn disconnect(&mut self) {
        self.generation += 1;
        self.active.clear();
        if let Some(source) = self.source.take() {
            let _ = source.close(Some(1000), Some("closed"));
        }
        for (_, (ws, _)) in self.clients.drain() {
            let _ = ws.close(Some(1011), Some("source unavailable"));
        }
    }
    fn sync(&mut self) {
        let Some(ws) = &self.source else {
            return;
        };
        let wanted: HashSet<String> = self
            .clients
            .values()
            .flat_map(|(_, c)| c.iter().cloned())
            .collect();
        let mut failed = false;
        for (action, list) in [
            ("subscribe", wanted.difference(&self.active)),
            ("unsubscribe", self.active.difference(&wanted)),
        ] {
            for channel in list {
                if ws
                    .send(&json!({"action":action,"channel":channel}))
                    .is_err()
                {
                    failed = true;
                }
            }
        }
        if failed {
            self.disconnect();
            return;
        }
        self.active = wanted;
    }
    fn deliver(&mut self, channel: &str, text: &str) {
        let mut lost = Vec::new();
        for (id, (ws, topics)) in &self.clients {
            if topics.iter().any(|v| v == channel) && ws.send_with_str(text).is_err() {
                lost.push(*id);
            }
        }
        for id in lost {
            self.leave(id);
        }
    }
}

async fn listen(room: Rc<RefCell<Room>>, generation: u64, key: String) -> Result<()> {
    let req = upstream("ws", &key, true)?;
    let connect = async move { Fetch::Request(req).send().await };
    let Either::Left((res, _)) = select(
        Box::pin(connect),
        Box::pin(Delay::from(Duration::from_secs(10))),
    )
    .await
    else {
        return Ok(());
    };
    let Some(ws) = res?.websocket() else {
        return Ok(());
    };
    let mut events = ws.events()?;
    ws.accept()?;
    if room.borrow().generation != generation {
        return ws.close(Some(1000), Some("no viewers"));
    }
    let mut ready = false;
    loop {
        let tick = Delay::from(Duration::from_secs(if ready { 25 } else { 10 }));
        let frame = match select(events.next(), Box::pin(tick)).await {
            Either::Left((Some(Ok(WebsocketEvent::Message(m))), _)) => m,
            Either::Right(_) if ready => {
                if room.borrow().generation != generation {
                    break;
                }
                ws.send(&json!({"action":"ping","channel":"live-scores"}))?;
                continue;
            }
            _ => break,
        };
        let mut state = room.borrow_mut();
        if state.generation != generation {
            break;
        }
        let msg: Value = frame.json()?;
        if msg["type"] == "welcome" && msg["sport"] == "football" {
            ready = true;
            state.source = Some(ws.clone());
            state.sync();
        } else if msg["type"] == "error" && !msg["channel"].is_string() {
            break;
        } else if ready && let Some((channel, text)) = update(&msg) {
            state.deliver(&channel, &text);
        }
    }
    let _ = ws.close(Some(1000), Some("end"));
    Ok(())
}
