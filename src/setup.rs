//! Les pages de réglages, montrées par le Core dans ses onglets et, à qui n'est pas administrateur,
//! par Intercom : la matrice, ses ports et les IFB (`intercom.routing`), les panels
//! (`intercom.panels`), les partylines (`intercom.lines`), les touches (`intercom.keys`, `.all`).
//! Chaque fenêtre s'enregistre seule. Une chose renommée ou renumérotée est suivie partout (les
//! ports des panels et des lignes, les cibles des touches) ; supprimée, ses touches s'effacent.
//! Les sources et les destinations se règlent dans le Core (Routage) : ici, seulement leur canal.
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    http::StatusCode,
    response::Response,
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

use crate::{
    api::{allowed, keys_of, may_set_keys},
    blocking,
    config::{Ifb, Keys, PanelDef, Partyline, Port, Settings, Target},
    core::{source_of, AudioFlow},
    user::User,
    ApiResult, App,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/config", get(config))
        .route("/api/config/levels", get(levels))
        .route("/api/config/matrix", put(put_matrix))
        .route("/api/config/link", put(put_link))
        .route("/api/config/{what}", post(create))
        .route("/api/config/{what}/{id}", put(change).delete(remove))
        .route("/api/config/panels/{id}/duplicate", post(duplicate))
        .route("/api/panels/{n}/keys", get(keys))
        .route("/api/panels/{n}/swap", post(swap))
        .route("/api/panels/{n}/copy", post(copy))
}

fn bad(e: String) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, e)
}

/// Les droits de ces pages.
const SETTINGS: [&str; 3] = ["intercom.routing", "intercom.panels", "intercom.lines"];

/// Le droit de changer une chose des réglages.
fn right_of(what: &str) -> Option<&'static str> {
    match what {
        "ports" | "ifbs" => Some("intercom.routing"),
        "panels" => Some("intercom.panels"),
        "partylines" => Some("intercom.lines"),
        _ => None,
    }
}

fn need(s: &App, me: &User, one: &[&str]) -> ApiResult<()> {
    if s.access(me) && one.iter().any(|r| me.can(r)) {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "only the server administrators".into()))
    }
}

/// Le droit sur `what` ; inconnu : 404 à qui voit les réglages.
fn need_for(s: &App, me: &User, what: &str) -> ApiResult<()> {
    match right_of(what) {
        Some(r) => need(s, me, &[r]),
        None => need(s, me, &SETTINGS).and(Err((StatusCode::NOT_FOUND, "not found".into()))),
    }
}

/// Le nom d'un son, tel que le Core le montre, et combien de canaux il a (0 : pas su).
fn flow_view(sources: &Value, flows: &[AudioFlow], sound: &str) -> Value {
    if sound.is_empty() {
        return Value::Null;
    }
    let key = source_of(sources, sound);
    let flow = flows.iter().find(|f| f.name == sound);
    let label = sources["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["key"] == key.as_str())
        .and_then(|s| s["label"].as_str())
        .map(str::to_string)
        .or_else(|| flow.map(|f| f.label.clone()))
        .unwrap_or_else(|| sound.to_string());
    json!({ "key": key, "label": label, "from": from_of(sources, &key), "channels": flow.map_or(0, |f| f.channels) })
}

/// D'où vient une source, en court (« 2110 », « NDI »…). Une entrée ST 2110 sans image n'est que du
/// son pour le Core : c'est sa clé qui le dit.
fn from_of(sources: &Value, key: &str) -> &'static str {
    if key.starts_with("2110in/") {
        return "2110";
    }
    let kind = sources["sources"].as_array().into_iter().flatten().find(|s| s["key"] == key).and_then(|s| s["kind"].as_str());
    match kind {
        Some("2110") => "2110",
        Some("sdi") => "SDI",
        Some("ndi") => "NDI",
        Some("stream") => "IP",
        _ => "",
    }
}

/// Tout ce que montrent les pages de réglages.
async fn config(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    need(&s, &me, &SETTINGS)?;
    let s2 = s.clone();
    let (sources, flows, people) = blocking(move || {
        let sources = s2.core.sources().map(|v| (*v).clone()).unwrap_or(Value::Null);
        let people = s2.core.people().map(|v| (*v).clone()).unwrap_or(Value::Null);
        (sources, s2.core.audio_flows(), people)
    })
    .await?;
    let cfg = s.hub.config();
    let set = &cfg.settings;
    let flow = |sound: &str| flow_view(&sources, &flows, sound);
    let uses = |t: Target| cfg.keys.uses(&t);
    let names = |k: &str| -> Vec<Value> {
        let l = people[k].as_array().cloned().unwrap_or_default();
        l.iter()
            .filter(|x| x["disabled"] != true)
            .filter_map(|x| {
                let id = x["id"].as_str()?;
                let name = x["name"].as_str().filter(|n| !n.is_empty()).or(x["username"].as_str()).unwrap_or(id);
                Some(json!({ "id": id, "name": name }))
            })
            .collect()
    };
    Ok(Json(json!({
        "gate": s.remotes.way(),
        "matrix": set.matrix,
        "link": set.link,
        "vox": set.vox,
        "ports": set.ports.iter().map(|p| json!({
            "number": p.number, "name": p.name, "rx": flow(&p.rx), "rxCh": p.rx_ch, "tx": flow(&p.tx), "txCh": p.tx_ch,
            "uses": uses(Target::Port(p.number)),
        })).collect::<Vec<_>>(),
        "panels": set.panels.iter().map(|p| json!({
            "number": p.number, "name": p.name, "port": p.port, "user": p.user, "group": p.group,
            "remote": if p.remote.is_empty() { Value::Null } else { json!(crate::remote::path(&p.remote)) },
            "away": s.remotes.since(p.number), "keys": cfg.keys.count(p.number), "edit": may_set_keys(p, &me), "open": s.hub.openers(p.number), "uses": uses(Target::Panel(p.number)),
        })).collect::<Vec<_>>(),
        "partylines": set.partylines.iter().map(|l| json!({
            "alias": l.alias, "name": l.name, "port": l.port, "uses": uses(Target::Pl(l.alias.clone())),
        })).collect::<Vec<_>>(),
        "ifbs": set.ifbs.iter().map(|l| json!({
            "alias": l.alias, "name": l.name, "program": flow(&l.program), "programCh": l.program_ch, "port": l.port,
            "dim": l.dim, "uses": uses(Target::Ifb(l.alias.clone())),
        })).collect::<Vec<_>>(),
        "links": set.panels.iter().flat_map(|p| {
            cfg.keys.links(p.number).into_iter().filter(|(t, _)| set.has(t)).map(|(t, l)| json!({
                "panel": p.number, "target": t, "talk": l.talk, "listen": l.listen,
                "groupTalk": l.group_talk, "groupListen": l.group_listen,
            })).collect::<Vec<_>>()
        }).collect::<Vec<_>>(),
        // Les personnes et leurs groupes : pour donner un panel.
        "users": if me.can("intercom.panels") { names("users") } else { Vec::new() },
        "groups": if me.can("intercom.panels") { names("groups") } else { Vec::new() },
    })))
}

/// Les niveaux des réglages, dix fois par seconde quand ils changent (WebSocket).
async fn levels(State(s): State<Arc<App>>, me: User, up: WebSocketUpgrade) -> ApiResult<Response> {
    need(&s, &me, &SETTINGS)?;
    Ok(up.on_upgrade(move |socket| feed(s, socket)))
}

async fn feed(s: Arc<App>, mut socket: WebSocket) {
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last = Value::Null;
    loop {
        tokio::select! {
            m = socket.recv() => match m {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                _ => {}
            },
            _ = tick.tick() => {
                let v = s.hub.all_levels();
                if v != last {
                    if socket.send(Message::Text(v.to_string().into())).await.is_err() {
                        return;
                    }
                    last = v;
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct MatrixBody {
    matrix: String,
    link: String,
    vox: f32,
}

async fn put_matrix(State(s): State<Arc<App>>, me: User, Json(b): Json<MatrixBody>) -> ApiResult<StatusCode> {
    need(&s, &me, &["intercom.routing"])?;
    s.edit(|set, _| {
        (set.matrix, set.link, set.vox) = (b.matrix, b.link, b.vox);
        Ok(())
    })
    .map_err(bad)?;
    tracing::info!("matrix changed by {}", me.name);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct LinkBody {
    panel: u32,
    target: Target,
    talk: bool,
    listen: bool,
}

/// Ce qu'un panel peut faire avec une cible (la page Liaisons) : ses touches suivent.
async fn put_link(State(s): State<Arc<App>>, me: User, Json(b): Json<LinkBody>) -> ApiResult<StatusCode> {
    match &b.target {
        Target::Pl(_) => need(&s, &me, &["intercom.lines"])?,
        Target::Port(_) | Target::Ifb(_) => need(&s, &me, &["intercom.routing"])?,
        // Un panel vers un autre : ce n'est qu'une touche.
        Target::Panel(_) => drop(keys_of(&s, &s.hub.config().settings, &me, b.panel)?),
    }
    s.edit(|set, keys| {
        if set.panel(b.panel).is_none() || !set.has(&b.target) || b.target == Target::Panel(b.panel) {
            return Err("not found".into());
        }
        let name = match &b.target {
            Target::Port(n) => set.port(*n).map(|p| p.name.clone()),
            Target::Panel(n) => set.panel(*n).map(|p| p.name.clone()),
            Target::Pl(a) => set.partyline(a).map(|l| l.name.clone()),
            Target::Ifb(a) => set.ifb(a).map(|(_, l)| l.name.clone()),
        };
        keys.set_link(b.panel, &b.target, b.talk, b.listen, &set.alias_of(&b.target), &name.unwrap_or_default())
    })
    .map_err(bad)?;
    tracing::info!("panel {} and {}: talk {}, listen {}, by {}", b.panel, b.target, b.talk, b.listen, me.name);
    Ok(StatusCode::NO_CONTENT)
}

fn read<T: for<'a> Deserialize<'a>>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

fn number(s: &str) -> Result<u32, String> {
    s.parse().map_err(|_| format!("bad number {s}"))
}

/// Pose `item` dans `l` : à la place de `old`, sinon au bout ; refusé si un autre a la même clé.
fn place<T, K: PartialEq>(l: &mut Vec<T>, old: Option<K>, item: T, key: impl Fn(&T) -> K) -> Result<(), String> {
    let at = match &old {
        Some(o) => Some(l.iter().position(|x| key(x) == *o).ok_or("not found")?),
        None => None,
    };
    if l.iter().enumerate().any(|(i, x)| Some(i) != at && key(x) == key(&item)) {
        return Err("already used".into());
    }
    match at {
        Some(i) => l[i] = item,
        None => l.push(item),
    }
    Ok(())
}

/// Un port changé de numéro : ceux qui y sont reliés le suivent.
fn move_port(set: &mut Settings, from: u32, to: u32) {
    let refs = set
        .panels
        .iter_mut()
        .map(|p| &mut p.port)
        .chain(set.partylines.iter_mut().map(|l| &mut l.port))
        .chain(set.ifbs.iter_mut().map(|l| &mut l.port));
    refs.filter(|p| **p == from).for_each(|p| *p = to);
}

/// Crée (`old` : None) ou change une chose des réglages, d'après sa clé (numéro ou alias).
fn put_item(set: &mut Settings, keys: &mut Keys, what: &str, old: Option<&str>, v: Value) -> Result<(), String> {
    let follow = |keys: &mut Keys, a: Target, b: Target| {
        if a != b {
            keys.retarget(&a, Some(&b));
        }
    };
    match what {
        "ports" => {
            let mut p: Port = read(v)?;
            if p.number == 0 {
                return Err("a number is needed".into());
            }
            let o = old.map(number).transpose()?;
            // Ce qu'il reçoit et envoie est routé dans le Core : gardé.
            let before = o.and_then(|n| set.port(n)).cloned().unwrap_or_default();
            (p.rx, p.tx) = (before.rx, before.tx);
            let n = p.number;
            place(&mut set.ports, o, p, |x| x.number)?;
            if let Some(o) = o {
                move_port(set, o, n);
                follow(keys, Target::Port(o), Target::Port(n));
            }
        }
        "panels" => {
            // À distance ou non : son adresse se fait ici, et reste la même. Pas dit : rien ne change.
            let away = v.get("away").and_then(Value::as_bool);
            let mut p: PanelDef = read(v)?;
            if p.number == 0 {
                return Err("a number is needed".into());
            }
            let o = old.map(number).transpose()?;
            let before = o.and_then(|n| set.panel(n)).map(|p| p.remote.clone()).unwrap_or_default();
            p.remote = match away {
                Some(false) => String::new(),
                Some(true) if before.is_empty() => crate::remote::token(),
                _ => before,
            };
            let n = p.number;
            place(&mut set.panels, o, p, |x| x.number)?;
            match o {
                Some(o) if o != n => {
                    let mine = keys.0.remove(&o).unwrap_or_default();
                    keys.0.insert(n, mine);
                    follow(keys, Target::Panel(o), Target::Panel(n));
                }
                // Un nouveau panel commence sans les touches d'un ancien du même numéro.
                None => drop(keys.0.remove(&n)),
                _ => {}
            }
        }
        "partylines" => {
            let mut l: Partyline = read(v)?;
            l.alias = l.alias.trim().to_string();
            if l.alias.is_empty() {
                return Err("an alias is needed".into());
            }
            let a = l.alias.clone();
            place(&mut set.partylines, old.map(str::to_string), l, |x| x.alias.clone())?;
            if let Some(o) = old {
                follow(keys, Target::Pl(o.into()), Target::Pl(a));
            }
        }
        "ifbs" => {
            // Qui l'interrompt, qui l'écoute (des panels) ; pas dit : rien ne change.
            let who = |k: &str| -> Result<Option<Vec<u32>>, String> { v.get(k).cloned().map(read).transpose() };
            let (talkers, listeners) = (who("talkers")?, who("listeners")?);
            let mut l: Ifb = read(v)?;
            l.alias = l.alias.trim().to_string();
            if l.alias.is_empty() {
                return Err("an alias is needed".into());
            }
            l.program = old.and_then(|o| set.ifb(o)).map(|(_, b)| b.program.clone()).unwrap_or_default();
            let (a, name) = (l.alias.clone(), l.name.clone());
            place(&mut set.ifbs, old.map(str::to_string), l, |x| x.alias.clone())?;
            if let Some(o) = old {
                follow(keys, Target::Ifb(o.into()), Target::Ifb(a.clone()));
            }
            let t = Target::Ifb(a);
            for p in &set.panels {
                let now = keys.links(p.number).remove(&t).unwrap_or_default();
                let talk = talkers.as_ref().map_or(now.talk, |x| x.contains(&p.number));
                let listen = listeners.as_ref().map_or(now.listen, |x| x.contains(&p.number));
                if (talk, listen) != (now.talk, now.listen) {
                    keys.set_link(p.number, &t, talk, listen, &set.alias_of(&t), &name)?;
                }
            }
        }
        _ => return Err("not found".into()),
    }
    Ok(())
}

/// Supprime une chose des réglages, et les touches qui ne joignaient qu'elle.
fn delete_item(set: &mut Settings, keys: &mut Keys, what: &str, id: &str) -> Result<(), String> {
    let t = match what {
        "ports" => Target::Port(number(id)?),
        "panels" => Target::Panel(number(id)?),
        "partylines" => Target::Pl(id.into()),
        "ifbs" => Target::Ifb(id.into()),
        _ => return Err("not found".into()),
    };
    if !set.has(&t) {
        return Err("not found".into());
    }
    match &t {
        Target::Port(n) => set.ports.retain(|p| p.number != *n),
        Target::Panel(n) => {
            set.panels.retain(|p| p.number != *n);
            keys.0.remove(n);
        }
        Target::Pl(a) => set.partylines.retain(|l| l.alias != *a),
        Target::Ifb(a) => set.ifbs.retain(|l| l.alias != *a),
    }
    keys.retarget(&t, None);
    Ok(())
}

async fn create(State(s): State<Arc<App>>, me: User, Path(what): Path<String>, Json(v): Json<Value>) -> ApiResult<StatusCode> {
    need_for(&s, &me, &what)?;
    s.edit(|set, keys| put_item(set, keys, &what, None, v)).map_err(bad)?;
    tracing::info!("{what}: one added by {}", me.name);
    Ok(StatusCode::NO_CONTENT)
}

async fn change(
    State(s): State<Arc<App>>,
    me: User,
    Path((what, id)): Path<(String, String)>,
    Json(v): Json<Value>,
) -> ApiResult<StatusCode> {
    need_for(&s, &me, &what)?;
    s.edit(|set, keys| put_item(set, keys, &what, Some(&id), v)).map_err(bad)?;
    tracing::info!("{what} {id} changed by {}", me.name);
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(State(s): State<Arc<App>>, me: User, Path((what, id)): Path<(String, String)>) -> ApiResult<StatusCode> {
    need_for(&s, &me, &what)?;
    s.edit(|set, keys| delete_item(set, keys, &what, &id)).map_err(bad)?;
    tracing::info!("{what} {id} removed by {}", me.name);
    Ok(StatusCode::NO_CONTENT)
}

/// Le même panel sous le premier numéro libre, avec ses touches ; sans port (il est au premier).
fn duplicate_panel(set: &mut Settings, keys: &mut Keys, id: u32) -> Result<u32, String> {
    let mut p = set.panel(id).cloned().ok_or("no such panel")?;
    p.number = (1..).find(|n| set.panel(*n).is_none()).unwrap_or(1);
    p.port = 0;
    p.remote.clear();
    keys.copy(id, p.number);
    let n = p.number;
    set.panels.push(p);
    Ok(n)
}

async fn duplicate(State(s): State<Arc<App>>, me: User, Path(id): Path<u32>) -> ApiResult<Json<Value>> {
    need(&s, &me, &["intercom.panels"])?;
    let n = s.edit(|set, keys| duplicate_panel(set, keys, id)).map_err(bad)?;
    tracing::info!("panel {id} duplicated as {n} by {}", me.name);
    Ok(Json(json!({ "number": n })))
}

/// Les touches d'un panel, sans l'ouvrir (la page Touches des réglages).
async fn keys(State(s): State<Arc<App>>, me: User, Path(n): Path<u32>) -> ApiResult<Json<Value>> {
    let cfg = s.hub.config();
    keys_of(&s, &cfg.settings, &me, n)?;
    Ok(Json(json!({ "keys": cfg.keys.slots(n) })))
}

#[derive(Deserialize)]
struct Swap {
    from: usize,
    to: usize,
}

/// Déplace une touche (sur une autre : elles s'échangent).
async fn swap(State(s): State<Arc<App>>, me: User, Path(n): Path<u32>, Json(b): Json<Swap>) -> ApiResult<StatusCode> {
    keys_of(&s, &s.hub.config().settings, &me, n)?;
    s.edit(|set, keys| {
        set.panel(n).ok_or("no such panel")?;
        keys.swap(n, b.from, b.to)
    })
    .map_err(bad)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CopyTo {
    to: u32,
}

/// Copie toutes les touches d'un panel sur un autre, à la place des siennes : le droit sur les
/// touches de l'autre, et voir le premier.
async fn copy(State(s): State<Arc<App>>, me: User, Path(n): Path<u32>, Json(b): Json<CopyTo>) -> ApiResult<StatusCode> {
    let cfg = s.hub.config();
    keys_of(&s, &cfg.settings, &me, b.to)?;
    if !cfg.settings.panel(n).is_none_or(|p| allowed(p, &me) || may_set_keys(p, &me)) {
        return Err((StatusCode::FORBIDDEN, "this panel is not yours".into()));
    }
    s.edit(|set, keys| {
        set.panel(n).and(set.panel(b.to)).filter(|_| n != b.to).ok_or("no such panel")?;
        keys.copy(n, b.to);
        Ok(())
    })
    .map_err(bad)?;
    tracing::info!("keys of panel {n} copied to {} by {}", b.to, me.name);
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Key;

    fn start() -> (Settings, Keys) {
        let set = Settings {
            ports: vec![Port { number: 101, rx: "2110/rx".into(), tx: "2110/tx".into(), rx_ch: 1, tx_ch: 1, ..Default::default() }],
            panels: vec![PanelDef { number: 1, port: 101, ..Default::default() }, PanelDef { number: 2, ..Default::default() }],
            partylines: vec![Partyline { alias: "PL 1".into(), port: 101, ..Default::default() }],
            ifbs: vec![Ifb { alias: "IFB 1".into(), program: "2110/pgm".into(), port: 101, ..Default::default() }],
            ..Default::default()
        };
        let mut keys = Keys::default();
        for (i, t) in ["port:101", "panel:2", "pl:PL 1", "ifb:IFB 1"].iter().enumerate() {
            keys.set(1, i, Some(Key { alias: "K".into(), targets: vec![t.parse().unwrap()], ..Default::default() })).unwrap();
        }
        (set, keys)
    }

    #[test]
    fn a_renamed_thing_is_followed_and_keeps_its_routing() {
        let (mut s, mut k) = start();
        put_item(&mut s, &mut k, "ports", Some("101"), json!({ "number": 201, "name": "Réal", "rx": "ignoré", "rxCh": 3, "txCh": 2 })).unwrap();
        let p = s.port(201).unwrap();
        assert_eq!((p.rx.as_str(), p.tx.as_str(), p.rx_ch), ("2110/rx", "2110/tx", 3));
        assert_eq!((s.panels[0].port, s.partylines[0].port, s.ifbs[0].port), (201, 201, 201));
        assert_eq!(k.get(1, 0).unwrap().targets, vec![Target::Port(201)]);
        put_item(&mut s, &mut k, "panels", Some("1"), json!({ "number": 9, "name": "Réal", "port": 201 })).unwrap();
        assert_eq!((k.count(1), k.count(9)), (0, 4));
        put_item(&mut s, &mut k, "partylines", Some("PL 1"), json!({ "alias": "PL A" })).unwrap();
        put_item(&mut s, &mut k, "ifbs", Some("IFB 1"), json!({ "alias": "IFB A", "programCh": 2 })).unwrap();
        assert_eq!(s.ifbs[0].program, "2110/pgm");
        assert_eq!(k.get(9, 2).unwrap().targets, vec![Target::Pl("PL A".into())]);
        assert_eq!(k.get(9, 3).unwrap().targets, vec![Target::Ifb("IFB A".into())]);
    }

    #[test]
    fn an_ifb_says_who_interrupts_and_who_listens() {
        let (mut s, mut k) = start();
        let t = Target::Ifb("IFB A".into());
        // Renommé dans la même fenêtre : les touches suivent, puis les droits.
        put_item(&mut s, &mut k, "ifbs", Some("IFB 1"), json!({ "alias": "IFB A", "name": "Plateau", "talkers": [2], "listeners": [1] })).unwrap();
        assert_eq!((k.may(1, &t), k.may(2, &t)), ((false, true), (true, false)));
        assert_eq!((k.get(2, 0).unwrap().alias.as_str(), k.get(2, 0).unwrap().name.as_str()), ("IFB A", "Plateau"));
        // Rien de dit : rien ne change.
        put_item(&mut s, &mut k, "ifbs", Some("IFB A"), json!({ "alias": "IFB A", "port": 101 })).unwrap();
        assert_eq!((k.may(1, &t), k.may(2, &t)), ((false, true), (true, false)));
        put_item(&mut s, &mut k, "ifbs", Some("IFB A"), json!({ "alias": "IFB A", "talkers": [], "listeners": [] })).unwrap();
        assert_eq!(k.uses(&t), 0);
    }

    #[test]
    fn a_number_or_an_alias_serves_once() {
        let (mut s, mut k) = start();
        assert_eq!(put_item(&mut s, &mut k, "panels", None, json!({ "number": 2 })), Err("already used".into()));
        assert_eq!(put_item(&mut s, &mut k, "panels", Some("1"), json!({ "number": 2 })), Err("already used".into()));
        assert!(put_item(&mut s, &mut k, "panels", None, json!({ "number": 0 })).is_err());
        assert!(put_item(&mut s, &mut k, "partylines", None, json!({ "alias": " " })).is_err());
        assert!(put_item(&mut s, &mut k, "ports", Some("999"), json!({ "number": 5 })).is_err());
        put_item(&mut s, &mut k, "panels", None, json!({ "number": 3 })).unwrap();
        assert_eq!(s.panels.len(), 3);
    }

    #[test]
    fn a_deleted_thing_takes_its_keys() {
        let (mut s, mut k) = start();
        delete_item(&mut s, &mut k, "ports", "101").unwrap();
        delete_item(&mut s, &mut k, "partylines", "PL 1").unwrap();
        s.clamp();
        assert_eq!((k.count(1), s.panels[0].port), (2, 0));
        delete_item(&mut s, &mut k, "panels", "1").unwrap();
        assert_eq!((k.0.len(), s.panels.len()), (0, 1));
        assert!(delete_item(&mut s, &mut k, "panels", "1").is_err());
    }

    #[test]
    fn a_remote_panel_keeps_its_address() {
        let (mut s, mut k) = start();
        let put = |s: &mut Settings, k: &mut Keys, v: Value| put_item(s, k, "panels", Some("1"), v).map(|_| s.panel(1).unwrap().remote.clone());
        let a = put(&mut s, &mut k, json!({ "number": 1, "away": true })).unwrap();
        assert_eq!(a.len(), 16);
        // Ce qu'on envoie ne choisit jamais l'adresse.
        assert_eq!(put(&mut s, &mut k, json!({ "number": 1, "name": "X", "remote": "moi" })).unwrap(), a);
        assert_eq!(put(&mut s, &mut k, json!({ "number": 1, "away": true })).unwrap(), a);
        let n = duplicate_panel(&mut s, &mut k, 1).unwrap();
        assert_eq!(s.panel(n).unwrap().remote, "");
        assert_eq!(put(&mut s, &mut k, json!({ "number": 1, "away": false })).unwrap(), "");
        assert_ne!(put(&mut s, &mut k, json!({ "number": 1, "away": true })).unwrap(), a);
    }

    #[test]
    fn a_panel_is_duplicated_without_its_port() {
        let (mut s, mut k) = start();
        assert_eq!(duplicate_panel(&mut s, &mut k, 1).unwrap(), 3);
        assert_eq!((s.panel(3).unwrap().port, k.count(3)), (0, 4));
    }

    #[test]
    fn the_name_of_a_flow() {
        let sources = json!({ "sources": [{ "key": "2110in/a", "label": "ODIN vers 1", "way": "in", "audio": ["2110/a"] }] });
        let flows = [AudioFlow { name: "2110/a".into(), label: "x".into(), input: true, channels: 8, group: "a".into() }];
        assert_eq!(flow_view(&sources, &flows, "2110/a"), json!({ "key": "2110in/a", "label": "ODIN vers 1", "from": "2110", "channels": 8 }));
        assert_eq!(flow_view(&Value::Null, &flows, "2110/a")["label"], "x");
        assert_eq!(flow_view(&sources, &flows, "2110/b")["label"], "2110/b");
        assert!(flow_view(&sources, &flows, "").is_null());
    }

    /// Les droits de la fiche.
    fn declared() -> Vec<String> {
        include_str!("../strata-app.toml")
            .split("[[rights]]")
            .skip(1)
            .map(|b| {
                let id = b.lines().find_map(|l| l.strip_prefix("id = \"")).unwrap();
                id.trim_end_matches('"').to_string()
            })
            .collect()
    }

    /// Le panel 1 est à u1, le 2 à u2, le 3 à tous.
    fn test_app(name: &str) -> (Arc<App>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("strata-intercom-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut set, keys) = start();
        set.panels[0].user = "u1".into();
        set.panels[1].user = "u2".into();
        set.panels.push(PanelDef { number: 3, ..Default::default() });
        let app = App {
            data_dir: dir.clone(),
            core: crate::core::Core::new("http://127.0.0.1:9"),
            hub: crate::hub::Hub::new(set, keys),
            write: Default::default(),
            mxl: Default::default(),
            failed: Default::default(),
            remotes: Default::default(),
        };
        (Arc::new(app), dir)
    }

    /// Une requête de u1 avec ces droits (None : administrateur) : statut et texte.
    async fn ask(s: &Arc<App>, rights: Option<&[&str]>, method: &str, path: &str, body: Value) -> (u16, String) {
        use tower::ServiceExt;
        let mut r = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("x-strata-user-id", "u1")
            .header("x-strata-admin", if rights.is_none() { "1" } else { "0" });
        if let Some(l) = rights {
            r = r.header("x-strata-rights", l.join(","));
        }
        let app = routes().merge(crate::api::routes()).merge(crate::remote::routes()).with_state(s.clone());
        let res = app.oneshot(r.body(axum::body::Body::from(body.to_string())).unwrap()).await.unwrap();
        let code = res.status().as_u16();
        let b = axum::body::to_bytes(res.into_body(), 1 << 22).await.unwrap();
        (code, String::from_utf8_lossy(&b).into_owned())
    }

    /// Chaque droit écrit dans le code est dans la fiche, et chacun de la fiche y est.
    #[test]
    fn rights_of_the_code_are_the_declared_ones() {
        let fiche = declared();
        let mut used = std::collections::BTreeSet::new();
        for src in [include_str!("api.rs"), include_str!("setup.rs"), include_str!("remote.rs"), include_str!("strata.rs"), include_str!("main.rs")] {
            let code = src.split("#[cfg(test)]\nmod tests").next().unwrap();
            for x in code.split("\"intercom.").skip(1) {
                let id = format!("intercom.{}", x.split('"').next().unwrap());
                assert!(fiche.contains(&id), "{id} is not in strata-app.toml");
                used.insert(id);
            }
        }
        assert_eq!(used.len(), fiche.len(), "{used:?}");
    }

    /// Chaque geste demande son droit et lui seul (en plus de l'accès).
    #[tokio::test(flavor = "multi_thread")]
    async fn each_gesture_has_its_right() {
        let (s, dir) = test_app("rights");
        let fiche = declared();
        let key = json!({ "key": { "alias": "K", "kind": "direct", "targets": ["port:101"] } });
        let link = |panel: u32, t: &str| json!({ "panel": panel, "target": t, "talk": true, "listen": true });
        let (routing, panels, lines, keys, all) = ("intercom.routing", "intercom.panels", "intercom.lines", "intercom.keys", "intercom.keys.all");
        let gestures: Vec<(&str, &str, &str, Value)> = vec![
            (routing, "PUT", "/api/config/matrix", json!({ "matrix": "M", "link": "", "vox": -40.0 })),
            (routing, "POST", "/api/config/ports", json!({ "number": 150 })),
            (routing, "PUT", "/api/config/ports/150", json!({ "number": 151 })),
            (routing, "DELETE", "/api/config/ports/151", Value::Null),
            (routing, "POST", "/api/config/ifbs", json!({ "alias": "IFB 9", "talkers": [2] })),
            (routing, "PUT", "/api/config/ifbs/IFB%209", json!({ "alias": "IFB 8" })),
            (routing, "DELETE", "/api/config/ifbs/IFB%208", Value::Null),
            (routing, "PUT", "/api/config/link", link(2, "ifb:IFB 1")),
            (routing, "PUT", "/api/config/link", link(2, "port:101")),
            (panels, "POST", "/api/config/panels", json!({ "number": 50 })),
            (panels, "PUT", "/api/config/panels/50", json!({ "number": 51 })),
            (panels, "PUT", "/api/config/panels/51", json!({ "number": 51, "away": true })),
            (panels, "POST", "/api/panels/51/remote/renew", Value::Null),
            (panels, "POST", "/api/panels/51/remote/cut", Value::Null),
            (panels, "POST", "/api/config/panels/51/duplicate", Value::Null),
            (panels, "DELETE", "/api/config/panels/51", Value::Null),
            (lines, "POST", "/api/config/partylines", json!({ "alias": "PL 9" })),
            (lines, "PUT", "/api/config/partylines/PL%209", json!({ "alias": "PL 8" })),
            (lines, "DELETE", "/api/config/partylines/PL%208", Value::Null),
            (lines, "PUT", "/api/config/link", link(2, "pl:PL 1")),
            // Ses panels (le sien, celui de tous), puis celui d'un autre.
            (keys, "PUT", "/api/panels/1/keys/9", key.clone()),
            (keys, "PUT", "/api/panels/3/keys/9", key.clone()),
            (keys, "GET", "/api/panels/1/keys", Value::Null),
            (keys, "POST", "/api/panels/1/swap", json!({ "from": 9, "to": 10 })),
            (keys, "POST", "/api/panels/1/copy", json!({ "to": 3 })),
            (keys, "PUT", "/api/config/link", link(1, "panel:3")),
            (all, "PUT", "/api/panels/2/keys/9", key),
            (all, "GET", "/api/panels/2/keys", Value::Null),
            (all, "POST", "/api/panels/2/swap", json!({ "from": 9, "to": 10 })),
            (all, "POST", "/api/panels/1/copy", json!({ "to": 2 })),
            (all, "PUT", "/api/config/link", link(2, "panel:3")),
        ];
        for (right, method, path, body) in &gestures {
            let at = format!("{right} {method} {path}");
            let others: Vec<&str> = fiche.iter().map(String::as_str).filter(|r| r != right).collect();
            let (code, text) = ask(&s, Some(&others), method, path, body.clone()).await;
            assert_eq!(code, 403, "{at} without the right: {text}");
            assert_eq!(ask(&s, Some(&[*right]), method, path, body.clone()).await.0, 403, "{at} without the access");
            let (code, text) = ask(&s, Some(&["intercom.access", *right]), method, path, body.clone()).await;
            assert!(code == 200 || code == 204, "{at} with it: {code} {text}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Ce que chacun voit : les panels à ouvrir, ceux à régler, les réglages, les personnes.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_one_sees_his_part() {
        let (s, dir) = test_app("sees");
        let numbers = |text: &str, edit: bool| -> Vec<u64> {
            let v: Value = serde_json::from_str(text).unwrap();
            let l = v["panels"].as_array().unwrap().iter().filter(|p| !edit || p["edit"] == true);
            l.map(|p| p["number"].as_u64().unwrap()).collect()
        };
        let get = |rights: &'static [&'static str], path: &'static str| {
            let s = s.clone();
            async move { ask(&s, Some(rights), "GET", path, Value::Null).await }
        };
        // Régler les touches des autres n'ouvre pas leurs panels.
        assert_eq!(numbers(&get(&["intercom.access", "intercom.keys.all"], "/api/panels").await.1, false), [1, 3]);
        // Les siens d'abord.
        assert_eq!(numbers(&get(&["intercom.access", "intercom.open.all"], "/api/panels").await.1, false), [1, 3, 2]);
        assert_eq!(numbers(&get(&["intercom.access", "intercom.keys"], "/api/setup").await.1, true), [1, 3]);
        assert_eq!(numbers(&get(&["intercom.access", "intercom.keys.all"], "/api/setup").await.1, true), [2]);
        assert_eq!(get(&["intercom.access", "intercom.open.all"], "/api/setup").await.0, 403);
        // Copier demande aussi de voir le panel copié.
        let copy = |rights: &'static [&'static str]| ask(&s, Some(rights), "POST", "/api/panels/2/copy", json!({ "to": 1 }));
        assert_eq!(copy(&["intercom.access", "intercom.keys"]).await.0, 403);
        assert_eq!(copy(&["intercom.access", "intercom.keys", "intercom.open.all"]).await.0, 204);
        assert_eq!(copy(&["intercom.access", "intercom.keys", "intercom.keys.all"]).await.0, 204);
        // Les réglages : avec un de leurs droits ; pas avec ceux des touches.
        for r in [&["intercom.access", "intercom.routing"], &["intercom.access", "intercom.panels"], &["intercom.access", "intercom.lines"]] {
            assert_eq!(ask(&s, Some(r), "GET", "/api/config", Value::Null).await.0, 200);
        }
        let keys: &[&str] = &["intercom.access", "intercom.talk", "intercom.keys", "intercom.keys.all", "intercom.open.all"];
        assert_eq!(ask(&s, Some(keys), "GET", "/api/config", Value::Null).await.0, 403);
        assert_eq!(ask(&s, Some(keys), "POST", "/api/config/other", json!({})).await.0, 403);
        assert_eq!(ask(&s, None, "POST", "/api/config/other", json!({})).await.0, 404);
        assert_eq!(ask(&s, None, "GET", "/api/config", Value::Null).await.0, 200);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
