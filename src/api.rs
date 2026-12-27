//! L'API de l'interface : les panels de la personne, les touches (`intercom.keys`, `intercom.keys.all`), et le
//! WebSocket d'un panel (`/api/ws?panel=7`).
//!
//! Le WebSocket porte le son et l'état. Du navigateur : binaire `[1, PCM…]` (son micro, PCM 16
//! bits mono 48 kHz, des blocs de 10 ms), texte `{"op": "talk", "slot": 3, "on": true}` (voir
//! `hub::Cmd`). Du serveur : binaire `[2, PCM…]` (son haut-parleur, même format), texte
//! `{"t": "state", …}` (l'état du panel, à chaque changement), `{"t": "lv", "lv": […], "pl":
//! […]}` (les niveaux, dix fois par seconde), `{"t": "error", "error": "…"}`.
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

use crate::{
    config::{Key, PanelDef, Settings, KEYS, PAGES},
    hub::Cmd,
    mix,
    user::User,
    ApiResult, App,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/panels", get(panels))
        .route("/api/setup", get(setup))
        .route("/api/panels/{n}/keys/{slot}", put(set_key))
        .route("/api/ws", get(ws))
}

fn forbidden(what: &str) -> (StatusCode, String) {
    (StatusCode::FORBIDDEN, what.into())
}

/// À quel point un panel est à elle : 2 son compte, 1 son groupe, 0 à tous ; None : pas à elle.
pub fn rank(p: &PanelDef, u: &User) -> Option<u8> {
    if !p.user.is_empty() && p.user == u.id {
        Some(2)
    } else if !p.group.is_empty() && u.groups.contains(&p.group) {
        Some(1)
    } else if p.user.is_empty() && p.group.is_empty() {
        Some(0)
    } else {
        None
    }
}

/// Peut-elle ouvrir ce panel ? Les siens, ceux de ses groupes, ceux de tous ; tous avec
/// `intercom.open.all`.
pub fn allowed(p: &PanelDef, u: &User) -> bool {
    u.can("intercom.open.all") || rank(p, u).is_some()
}

/// Peut-elle changer les touches de ce panel ? Les siens (ceux de ses groupes et de tous
/// compris) avec `intercom.keys`, les autres avec `intercom.keys.all`.
pub fn may_set_keys(p: &PanelDef, u: &User) -> bool {
    u.can(if rank(p, u).is_some() { "intercom.keys" } else { "intercom.keys.all" })
}

/// Le panel `n`, si elle peut en changer les touches.
pub fn keys_of<'a>(s: &App, set: &'a Settings, me: &User, n: u32) -> ApiResult<&'a PanelDef> {
    let no = || forbidden("you cannot set up the keys");
    // Qui n'a aucun des deux droits n'apprend pas quels panels existent.
    if !s.access(me) || !(me.can("intercom.keys") || me.can("intercom.keys.all")) {
        return Err(no());
    }
    let p = set.panel(n).ok_or((StatusCode::NOT_FOUND, "no such panel".to_string()))?;
    if may_set_keys(p, me) {
        Ok(p)
    } else {
        Err(no())
    }
}

/// Les panels qu'elle peut ouvrir, les siens d'abord.
async fn panels(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    if !s.access(&me) {
        return Err(forbidden("no access to Intercom"));
    }
    let cfg = s.hub.config();
    let mut l: Vec<(&PanelDef, u8)> = cfg
        .settings
        .panels
        .iter()
        .filter(|p| allowed(p, &me))
        .map(|p| (p, rank(p, &me).map_or(0, |r| r + 1)))
        .collect();
    l.sort_by_key(|(p, r)| (std::cmp::Reverse(*r), p.number));
    let list: Vec<Value> = l
        .iter()
        .map(|(p, r)| json!({ "number": p.number, "name": p.name, "port": p.port, "mine": *r >= 2, "edit": may_set_keys(p, &me) }))
        .collect();
    Ok(Json(json!({
        "matrix": { "name": cfg.settings.matrix, "link": cfg.settings.link },
        "panels": list,
    })))
}

/// Ce qu'une touche peut joindre (l'éditeur des touches) ; `edit` : les panels dont elle peut
/// changer les touches.
async fn setup(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    if !s.access(&me) || !(me.can("intercom.keys") || me.can("intercom.keys.all")) {
        return Err(forbidden("you cannot set up the keys"));
    }
    let cfg = s.hub.config();
    let set = &cfg.settings;
    Ok(Json(json!({
        "ports": set.ports.iter().map(|p| json!({ "number": p.number, "name": p.name })).collect::<Vec<_>>(),
        "panels": set.panels.iter().map(|p| json!({ "number": p.number, "name": p.name, "edit": may_set_keys(p, &me) })).collect::<Vec<_>>(),
        "partylines": set.partylines.iter().map(|l| json!({ "alias": l.alias, "name": l.name })).collect::<Vec<_>>(),
        "ifbs": set.ifbs.iter().map(|l| json!({ "alias": l.alias, "name": l.name })).collect::<Vec<_>>(),
        "pages": PAGES,
        "perPage": KEYS,
    })))
}

#[derive(Deserialize)]
struct KeyBody {
    key: Option<Key>,
}

/// Pose (ou efface) une touche.
async fn set_key(
    State(s): State<Arc<App>>,
    me: User,
    Path((n, slot)): Path<(u32, usize)>,
    Json(b): Json<KeyBody>,
) -> ApiResult<Json<Value>> {
    let cfg = s.hub.config();
    keys_of(&s, &cfg.settings, &me, n)?;
    let key = match b.key {
        Some(k) => {
            let k = k.check().map_err(|e| (StatusCode::BAD_REQUEST, e))?;
            if let Some(t) = k.targets.iter().find(|t| !cfg.settings.has(t)) {
                return Err((StatusCode::BAD_REQUEST, format!("unknown target {t}")));
            }
            Some(k)
        }
        None => None,
    };
    s.edit(|_, keys| keys.set(n, slot, key)).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    tracing::info!("key {slot} of panel {n} changed by {}", me.name);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct WsQuery {
    panel: u32,
}

async fn ws(State(s): State<Arc<App>>, me: User, Query(q): Query<WsQuery>, up: WebSocketUpgrade) -> Response {
    let cfg = s.hub.config();
    let Some(p) = cfg.settings.panel(q.panel) else {
        return (StatusCode::NOT_FOUND, "no such panel").into_response();
    };
    if !s.access(&me) || !allowed(p, &me) {
        return forbidden("this panel is not yours").into_response();
    }
    let can_talk = me.can("intercom.talk");
    let panel = q.panel;
    tracing::info!("{} opens panel {panel}", me.name);
    let who = if me.display.is_empty() { me.name } else { me.display };
    up.on_upgrade(move |socket| session(s, socket, panel, can_talk, who))
}

fn text(t: &str, mut v: Value) -> Message {
    if let Some(o) = v.as_object_mut() {
        o.insert("t".into(), json!(t));
    }
    Message::Text(v.to_string().into())
}

/// Un navigateur sur un panel, jusqu'à ce qu'il se ferme.
async fn session(s: Arc<App>, mut socket: WebSocket, panel: u32, can_talk: bool, who: String) {
    let (client, mut audio) = s.hub.join(panel, &who);
    let mut ver = s.hub.subscribe();
    let mut levels = tokio::time::interval(Duration::from_millis(100));
    levels.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_state = String::new();
    let mut last_lv = Value::Null;
    let mut first = true;
    loop {
        let out: Option<Message> = tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break };
                match m {
                    Message::Binary(b) if b.first() == Some(&1) && b.len() <= 1 + 2 * 4800 => {
                        if can_talk {
                            client.mic.lock().unwrap().push(&mix::from_pcm16(&b[1..]));
                        }
                        None
                    }
                    Message::Text(t) => match serde_json::from_str::<Cmd>(&t) {
                        Ok(cmd) => s
                            .hub
                            .command(panel, cmd, can_talk)
                            .err()
                            .map(|e| text("error", json!({ "error": e }))),
                        Err(e) => Some(text("error", json!({ "error": e.to_string() }))),
                    },
                    Message::Close(_) => break,
                    _ => None,
                }
            }
            Some(pcm) = audio.recv() => Some(Message::Binary(pcm.into())),
            r = ver.changed(), if !first => {
                if r.is_err() {
                    break;
                }
                let v = s.hub.view(panel).to_string();
                (v != last_state).then(|| {
                    last_state = v.clone();
                    text("state", serde_json::from_str(&v).unwrap_or_default())
                })
            }
            _ = levels.tick() => {
                if first {
                    first = false;
                    last_state = s.hub.view(panel).to_string();
                    Some(text("state", serde_json::from_str(&last_state).unwrap_or_default()))
                } else {
                    let lv = s.hub.levels(panel);
                    (lv != last_lv).then(|| {
                        last_lv = lv.clone();
                        text("lv", lv)
                    })
                }
            }
        };
        if let Some(m) = out {
            if socket.send(m).await.is_err() {
                break;
            }
        }
    }
    s.hub.leave(client.id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_gets_a_panel() {
        let u = User { id: "u1".into(), groups: vec!["g1".into()], ..Default::default() };
        let p = |user: &str, group: &str| PanelDef { number: 1, user: user.into(), group: group.into(), ..Default::default() };
        assert_eq!(rank(&p("u1", ""), &u), Some(2));
        assert_eq!(rank(&p("", "g1"), &u), Some(1));
        assert_eq!(rank(&p("", ""), &u), Some(0));
        assert_eq!(rank(&p("u2", ""), &u), None);
        assert_eq!(rank(&p("", "g2"), &u), None);
        assert!(!allowed(&p("u2", ""), &u));
        let with = |r: &str| User { rights: Some(vec![r.into()]), ..u.clone() };
        assert!(allowed(&p("u2", ""), &with("intercom.open.all")));
        assert!(!allowed(&p("u2", ""), &with("intercom.keys.all")));
        // Ses touches : les siennes, celles de son groupe, celles de tous ; pas celles des autres.
        let (mine, all) = (with("intercom.keys"), with("intercom.keys.all"));
        for (user, group) in [("u1", ""), ("", "g1"), ("", "")] {
            assert!(may_set_keys(&p(user, group), &mine) && !may_set_keys(&p(user, group), &all));
        }
        assert!(!may_set_keys(&p("u2", ""), &mine) && may_set_keys(&p("u2", ""), &all));
        assert!(!may_set_keys(&p("u2", ""), &with("intercom.open.all")));
    }
}
