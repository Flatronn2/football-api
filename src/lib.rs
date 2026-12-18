//! Pure routing and payload shaping can be tested without a Workers runtime.
#[cfg(target_arch = "wasm32")]
mod edge;

use serde_json::{Value, json};
use subtle::ConstantTimeEq;

pub fn authorized(token: &str, header: &str) -> bool {
    token.len() >= 32
        && header
            .strip_prefix("Bearer ")
            .is_some_and(|v| bool::from(token.as_bytes().ct_eq(v.as_bytes())))
}

fn valid_id(id: &str) -> bool {
    (1..=15).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

fn valid_date(s: &str) -> bool {
    if s.len() != 10 || !s.is_ascii() || &s[4..5] != "-" || &s[7..8] != "-" {
        return false;
    }
    let (y, m, d) = (&s[..4], &s[5..7], &s[8..]);
    if ![y, m, d]
        .iter()
        .all(|x| x.bytes().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    let (year, month, day) = (
        y.parse::<u32>().unwrap(),
        m.parse::<usize>().unwrap(),
        d.parse::<u8>().unwrap(),
    );
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = [
        0,
        31,
        28 + u8::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    year > 0 && month <= 12 && day > 0 && day <= days[month]
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Route {
    Rest { path: String, section: &'static str },
    Live(Vec<String>),
}

pub fn route(path: &str, query: &str) -> Option<Route> {
    use Route::*;
    let rest = |path, section| Some(Rest { path, section });
    if path == "/v1/matches" {
        let mut date = None;
        let mut page = None;
        for param in query.split('&') {
            match param.split_once('=')? {
                ("date", v) if date.is_none() && valid_date(v) => date = Some(v),
                ("page", v) if page.is_none() && valid_id(v) && v.len() <= 4 => page = Some(v),
                _ => return None,
            }
        }
        let path = format!(
            "schedule/{}{}",
            date?,
            page.map(|n| format!("?page={n}")).unwrap_or_default()
        );
        return Some(Rest {
            path,
            section: "matches",
        });
    }
    if !query.is_empty() {
        return None;
    }
    let parts = path.strip_prefix("/v1/")?.split('/').collect::<Vec<_>>();
    match parts.as_slice() {
        ["live"] => Some(Live(vec!["live-scores".into()])),
        ["live", id] if valid_id(id) => Some(Live(
            ["", ":incidents", ":lineups", ":stats"]
                .map(|s| format!("match:{id}{s}"))
                .to_vec(),
        )),
        ["matches", "live"] => rest("live".into(), "matches"),
        ["matches", id] if valid_id(id) => rest(format!("match/{id}"), "match"),
        ["matches", id, detail] if valid_id(id) => {
            let (name, section) = match *detail {
                "lineups" => ("lineups", "lineups"),
                "statistics" => ("statistics", "stats"),
                "events" => ("incidents", "incidents"),
                "referees" => ("referee", "referee"),
                "players" => ("lineups", "players"),
                _ => return None,
            };
            rest(format!("match/{id}/{name}"), section)
        }
        _ => None,
    }
}

// Pick only UI fields. Never forward vendor payloads, player photos or transport metadata.
fn pick(v: &Value, names: &[&str]) -> Value {
    Value::Object(
        names
            .iter()
            .filter_map(|&k| {
                v.get(k)
                    .filter(|x| !x.is_object() && !x.is_array())
                    .map(|x| (k.to_string(), x.clone()))
            })
            .collect(),
    )
}
fn person(v: &Value) -> Value {
    pick(v, &["id", "name", "shortName", "position"])
}
fn rows(v: &Value, f: impl Fn(&Value) -> Value) -> Value {
    match v.as_array() {
        Some(a) => Value::Array(a.iter().map(f).collect()),
        None => Value::Null,
    }
}
fn summary(v: &Value) -> Value {
    let mut out = pick(
        v,
        &[
            "id",
            "eventId",
            "startTimestamp",
            "time.initial",
            "time.injuryTime1",
            "time.injuryTime2",
            "status.code",
            "status.type",
            "status.description",
            "homeScore.current",
            "awayScore.current",
            "changes.changeTimestamp",
            "time.currentPeriodStartTimestamp",
        ],
    );
    for side in ["homeTeam", "awayTeam", "tournament", "venue", "referee"] {
        if v[side].is_object() {
            out[side] = person(&v[side]);
        } else if let Some(name) = v[side].as_str() {
            out[side] = json!({"name":name});
        }
    }
    for side in ["homeScore", "awayScore"] {
        if let Some(score) = v[side].as_u64() {
            out[side] = json!({"current":score});
        } else if v[side].is_object() {
            out[side] = pick(
                &v[side],
                &[
                    "current",
                    "display",
                    "period1",
                    "period2",
                    "normaltime",
                    "overtime",
                    "penalties",
                ],
            );
        }
    }
    if let Some(status) = v["status"].as_str() {
        out["status"] = json!({"description":status});
    } else if v["status"].is_object() {
        out["status"] = pick(&v["status"], &["code", "type", "description"]);
    }
    if v["time"].is_object() {
        out["time"] = pick(
            &v["time"],
            &[
                "currentPeriodStartTimestamp",
                "initial",
                "injuryTime1",
                "injuryTime2",
            ],
        );
    }
    out
}
fn event(v: &Value) -> Value {
    let mut out = pick(
        v,
        &[
            "id",
            "incidentType",
            "incidentClass",
            "time",
            "addedTime",
            "isHome",
            "homeScore",
            "awayScore",
            "decision",
            "reason",
        ],
    );
    for role in ["player", "assist1", "playerIn", "playerOut"] {
        if v[role].is_object() {
            out[role] = person(&v[role]);
        }
    }
    out
}
fn team(v: &Value, with_stats: bool) -> Value {
    let mut out = pick(v, &["formation"]);
    out["players"] = rows(&v["players"], |p| {
        let mut x = pick(p, &["shirtNumber", "position", "substitute", "captain"]);
        x["player"] = person(&p["player"]);
        if with_stats {
            x["statistics"] = pick(
                &p["statistics"],
                &[
                    "minutesPlayed",
                    "rating",
                    "goals",
                    "goalAssist",
                    "expectedGoals",
                    "expectedAssists",
                    "totalPass",
                    "accuratePass",
                    "onTargetScoringAttempt",
                    "saves",
                ],
            );
        }
        x
    });
    out
}
fn stats(v: &Value) -> Value {
    rows(v, |period| {
        json!({
            "period":period["period"].as_str(),
            "groups":rows(&period["groups"],|g|json!({
                "name":g["groupName"].as_str(),
                "items":rows(&g["statisticsItems"],|item|pick(item,&["key","name","home","away","homeValue","awayValue","valueType"]))
            }))
        })
    })
}

pub fn view(section: &str, v: &Value) -> Option<Value> {
    if v["success"] == false {
        return None;
    }
    let v = v.get("data").unwrap_or(v);
    let body = match section {
        "matches" => rows(v.get("events").unwrap_or(v), summary),
        "match" => summary(v.get("match").or_else(|| v.get("event")).unwrap_or(v)),
        "incidents" => rows(v.get("incidents").unwrap_or(v), event),
        "stats" => stats(v.get("statistics").unwrap_or(v)),
        "referee" => person(v.get("referee").unwrap_or(v)),
        "players" | "lineups" => {
            let v = v.get("lineups").unwrap_or(v);
            if !v["home"].is_object() && !v["away"].is_object() {
                return None;
            }
            json!({"confirmed":v["confirmed"].as_bool(),"home":team(&v["home"],section=="players"),"away":team(&v["away"],section=="players")})
        }
        _ => return None,
    };
    (!body.is_null() && !body.as_object().is_some_and(|o| o.is_empty())).then_some(body)
}

pub fn update(msg: &Value) -> Option<(String, String)> {
    let channel = msg["channel"].as_str()?;
    let section = match channel.rsplit(':').next()? {
        "incidents" => "incidents",
        "stats" => "stats",
        "lineups" => "lineups",
        _ => "match",
    };
    let frame = match msg["type"].as_str()? {
        "subscribed" | "error" => json!({"type":msg["type"],"channel":channel}),
        "snapshot" | "update" => {
            let data = &msg["data"];
            let kind = if section == "match" && (data.is_array() || data["events"].is_array()) {
                "matches"
            } else {
                section
            };
            if data.is_null() {
                return None;
            }
            let Some(payload) = view(kind, data) else {
                return Some((
                    channel.into(),
                    json!({"type":"unavailable","channel":channel}).to_string(),
                ));
            };
            json!({"type":msg["type"],"channel":channel,"data":payload})
        }
        _ => return None,
    };
    Some((channel.into(), frame.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_open_proxy() {
        for path in [
            "/v1/matches/123/odds",
            "/v1/live/0",
            "/v1/live/23%2F",
            "/v1/matches/https://elsewhere",
            "/v1/matches/-1",
        ] {
            assert_eq!(route(path, ""), None);
        }
        assert!(route("/v1/matches/live", "url=https://example.org").is_none());
    }
    #[test]
    fn dates() {
        assert!(route("/v1/matches", "date=2024-02-29").is_some());
        for q in [
            "date=2025-02-29",
            "date=2026-00-10",
            "date=2026-10-11&extra",
            "date=2025-10-+1",
        ] {
            assert!(route("/v1/matches", q).is_none());
        }
    }
    #[test]
    fn pages() {
        let expected = Route::Rest {
            path: "schedule/2026-12-18?page=2".into(),
            section: "matches",
        };
        assert_eq!(
            route("/v1/matches", "page=2&date=2026-12-18"),
            Some(expected)
        );
        assert!(route("/v1/matches", "date=2026-12-18&page=0").is_none());
        assert!(route("/v1/matches", "date=2026-12-18&page=1&page=2").is_none());
    }
    #[test]
    fn auth_closed() {
        assert!(!authorized("", "Bearer "));
        let key = "x".repeat(32);
        assert!(authorized(&key, &format!("Bearer {key}")));
        assert!(!authorized(&key, "Bearer wrong"));
    }
    #[test]
    fn goal_and_correction() {
        for items in [
            json!([{"incidentType":"goal","player":{"id":4,"photo":"secret"}}]),
            json!([]),
        ] {
            let (_, frame) = update(
                &json!({"type":"update","channel":"match:7:incidents","data":{"incidents":items}}),
            )
            .unwrap();
            assert!(!frame.contains("secret"));
            assert_eq!(
                serde_json::from_str::<Value>(&frame).unwrap()["data"]
                    .as_array()
                    .unwrap()
                    .len(),
                items.as_array().unwrap().len()
            );
        }
    }
    #[test]
    fn partial_score() {
        let msg = json!({"type":"update","channel":"match:2","data":{"homeScore.current":0,"eventId":2,"odds":45}});
        let (_, s) = update(&msg).unwrap();
        assert!(s.contains("homeScore.current") && !s.contains("odds") && !s.contains("awayScore"));
    }
    #[test]
    fn flat_live_and_nested_details() {
        let flat = view(
            "matches",
            &json!({"success":true,"events":[{"id":1,"homeTeam":"A","homeScore":0,"status":"HT"}]}),
        )
        .unwrap();
        assert_eq!(flat[0]["homeTeam"]["name"], "A");
        assert_eq!(flat[0]["status"]["description"], "HT");
        assert_eq!(flat[0]["homeScore"]["current"], 0);
        let detail = view(
            "match",
            &json!({"success":true,"match":{"id":1,"referee":{"name":"Test"}}}),
        )
        .unwrap();
        assert_eq!(detail["referee"]["name"], "Test");
    }
    #[test]
    fn lineup_and_player_stats() {
        let data = json!({"data":{"confirmed":true,"home":{"players":[{"player":{"id":4},"statistics":{"rating":7.5,"secret":"ignore"}}]}}});
        let result = view("players", &data).unwrap();
        assert_eq!(
            result["home"]["players"][0]["statistics"],
            json!({"rating":7.5})
        );
        assert!(
            view("lineups", &data).unwrap()["home"]["players"][0]
                .get("statistics")
                .is_none()
        );
    }
    #[test]
    fn missing_is_not_zero() {
        assert!(view("stats", &json!({})).is_none());
        assert_eq!(view("incidents", &json!({"incidents":[]})), Some(json!([])));
    }
}
