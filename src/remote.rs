//! Un panel à distance : un réglage du panel (Réglages › Panels), pas une invitation. Il s'ouvre à
//! `https://intercom.<domaine de Gate>/l/<son adresse>`, sans compte ni appli, et se conduit comme
//! dans Strata : ses touches (parler, écouter), les appels, répondre, les écoutes, le micro coupé.
//! Une seule personne à la fois ; on la coupe quand on veut. L'adresse reste la même tant qu'on n'en
//! demande pas une autre.
//!
//! De dehors, on ne touche et on ne voit que ce panel : ni les réglages, ni ses touches à changer,
//! ni la liste des partylines.
//!
//! Le chemin public est `/l/` (`[relay]` de la fiche) ; par Strata Gate, le Core ajoute
//! `X-Strata-Gate` et demande ici qui est là (`[gate]`).
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Path, Query, State,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::watch;

use crate::{config::Target, hub::Cmd, mix, user::User, ApiResult, App};

/// L'adresse à donner dehors, dite par le Core (`/api/app/gate`).
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Way {
    pub url: String,
    pub connected: bool,
}

/// Une personne reliée à un panel.
struct Live {
    /// Son navigateur : le même revient sans attendre, un autre est refusé.
    me: String,
    conn: u64,
    since: u64,
    gate: bool,
    kbps: f32,
    ms: f32,
    end: watch::Sender<Option<&'static str>>,
}

#[derive(Default)]
pub struct Remotes {
    way: Mutex<Option<Way>>,
    live: Mutex<HashMap<u32, Live>>,
    next: Mutex<u64>,
    /// Les mauvais jetons, par adresse.
    tries: Mutex<HashMap<String, (Instant, u32)>>,
}

/// Plus rien reçu depuis : il n'est plus là.
const SILENT: Duration = Duration::from_secs(10);
const TRIES: u32 = 20;
const TRIES_FOR: Duration = Duration::from_secs(600);

fn now() -> u64 {
    crate::hub::now_ms() / 1000
}

impl Remotes {
    fn too_many(&self, ip: &str) -> bool {
        let t = self.tries.lock().unwrap();
        t.get(ip).is_some_and(|(at, n)| *n >= TRIES && at.elapsed() < TRIES_FOR)
    }

    fn wrong(&self, ip: &str) {
        let mut t = self.tries.lock().unwrap();
        t.retain(|_, (at, _)| at.elapsed() < TRIES_FOR);
        t.entry(ip.into()).or_insert((Instant::now(), 0)).1 += 1;
    }

    /// Ouvre un panel à distance ; une autre personne y est déjà : « busy ».
    fn enter(&self, panel: u32, me: &str, gate: bool) -> Result<(u64, watch::Receiver<Option<&'static str>>), &'static str> {
        let mut live = self.live.lock().unwrap();
        let mut since = now();
        if let Some(l) = live.get(&panel) {
            if l.me != me {
                return Err("busy");
            }
            l.end.send_replace(Some("moved"));
            since = l.since;
        }
        let mut next = self.next.lock().unwrap();
        *next += 1;
        let (end, seen) = watch::channel(None);
        live.insert(panel, Live { me: me.into(), conn: *next, since, gate, kbps: 0.0, ms: 0.0, end });
        Ok((*next, seen))
    }

    fn exit(&self, panel: u32, conn: u64) {
        let mut live = self.live.lock().unwrap();
        if live.get(&panel).is_some_and(|l| l.conn == conn) {
            live.remove(&panel);
        }
    }

    /// Coupe la personne reliée à ce panel ; elle ne revient pas toute seule.
    pub fn cut(&self, panel: u32) -> bool {
        let l = self.live.lock().unwrap().remove(&panel);
        l.is_some_and(|l| l.end.send_replace(Some("cut")).is_none())
    }

    fn measure(&self, panel: u32, conn: u64, kbps: Option<f32>, ms: Option<f32>) {
        if let Some(l) = self.live.lock().unwrap().get_mut(&panel).filter(|l| l.conn == conn) {
            l.kbps = kbps.unwrap_or(l.kbps);
            l.ms = ms.unwrap_or(l.ms);
        }
    }

    /// Ouvert à distance depuis (secondes, 1970).
    pub fn since(&self, panel: u32) -> Option<u64> {
        self.live.lock().unwrap().get(&panel).map(|l| l.since)
    }

    /// L'adresse de Gate.
    pub fn way(&self) -> Option<Way> {
        self.way.lock().unwrap().clone()
    }
}

/// Un jeton qui se dicte : ni i, l, o, 0, 1.
pub fn token() -> String {
    const ABC: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut raw = [0u8; 64];
    std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut raw)).expect("/dev/urandom");
    // Les octets au-delà du dernier multiple sont écartés : chaque signe a la même chance.
    let top = 256 / ABC.len() * ABC.len();
    raw.iter().filter(|b| (**b as usize) < top).take(16).map(|b| ABC[*b as usize % ABC.len()] as char).collect()
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/panels/{n}/remote/renew", post(renew))
        .route("/api/panels/{n}/remote/cut", post(cut))
        .route("/l/api/info/{token}", get(info))
        .route("/l/api/ws", get(ws))
        .route("/l/{*rest}", get(page))
        .route("/strata/gate", get(for_core))
        .route("/strata/gate/cut", post(cut_by_core))
}

/// Demande au Core l'adresse à donner dehors, toutes les trois secondes.
pub fn follow(app: Arc<App>) {
    loop {
        // Un Core d'avant, ou qui ne répond pas : la dernière connue reste.
        if let Ok(v) = app.core.get("/api/app/gate") {
            let new: Option<Way> = serde_json::from_value(v).ok().flatten();
            let mut way = app.remotes.way.lock().unwrap();
            if *way != new {
                tracing::info!("remote panels: {}", new.as_ref().map_or("no Gate", |w| &w.url));
                *way = new;
            }
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

/* ---------- Dans les réglages ---------- */

pub fn path(token: &str) -> String {
    format!("/l/{token}")
}

fn need(s: &App, me: &User) -> ApiResult<()> {
    if s.access(me) && me.can("intercom.panels") {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "only the server administrators".into()))
    }
}

/// Une autre adresse pour ce panel : l'ancienne ne mène plus nulle part.
async fn renew(State(s): State<Arc<App>>, me: User, Path(n): Path<u32>) -> ApiResult<StatusCode> {
    need(&s, &me)?;
    s.edit(|set, _| {
        let p = set.panels.iter_mut().find(|p| p.number == n && !p.remote.is_empty()).ok_or("not found")?;
        p.remote = token();
        Ok(())
    })
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    s.remotes.cut(n);
    tracing::info!("panel {n}: new remote address, by {}", me.name);
    Ok(StatusCode::NO_CONTENT)
}

async fn cut(State(s): State<Arc<App>>, me: User, Path(n): Path<u32>) -> ApiResult<StatusCode> {
    need(&s, &me)?;
    if s.remotes.cut(n) {
        tracing::info!("remote panel {n} cut by {}", me.name);
    }
    Ok(StatusCode::NO_CONTENT)
}

/* ---------- De dehors ---------- */

fn loopback(peer: SocketAddr) -> bool {
    peer.ip().to_canonical().is_loopback()
}

/// L'adresse de la personne : celle que donne le Core, sinon celle de la connexion.
fn client(h: &HeaderMap, peer: SocketAddr) -> String {
    let said = h.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit(',').next());
    said.filter(|_| loopback(peer)).map_or_else(|| peer.ip().to_string(), |v| v.trim().to_string())
}

/// Vient-elle de Gate ? Le Core le dit ; il retire cet en-tête à tous les autres.
fn from_gate(h: &HeaderMap, peer: SocketAddr) -> bool {
    loopback(peer) && h.get("x-strata-gate").is_some_and(|v| v == "1")
}

/// Le panel de cette adresse et son nom, ou pourquoi non.
fn find(s: &App, token: &str, ip: &str) -> Result<(u32, String), &'static str> {
    if s.remotes.too_many(ip) {
        return Err("later");
    }
    let cfg = s.hub.config();
    match cfg.settings.panels.iter().find(|p| !token.is_empty() && p.remote == token) {
        Some(p) => Ok((p.number, cfg.settings.alias_of(&Target::Panel(p.number)))),
        None => {
            s.remotes.wrong(ip);
            Err("unknown")
        }
    }
}

/// Ce que montre la page avant de rejoindre.
async fn info(
    State(s): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> Json<Value> {
    Json(match find(&s, &token, &client(&headers, peer)) {
        Ok((_, name)) => json!({ "name": name }),
        Err(why) => json!({ "why": why }),
    })
}

/// La page du panel à distance et ses fichiers, sous `/l/`.
async fn page(uri: Uri) -> Response {
    let rest = uri.path().trim_start_matches("/l/");
    let own = (rest.starts_with("assets/") && !rest.contains("..")) || rest == "worklet.js" || rest == "favicon.svg";
    let file = if own { rest } else { "remote.html" };
    let mut r = crate::file(file);
    let h = r.headers_mut();
    for (k, v) in [
        (
            "content-security-policy",
            "default-src 'self'; connect-src 'self' wss:; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        ("permissions-policy", "microphone=(self), screen-wake-lock=(self), camera=(), geolocation=()"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("x-robots-tag", "noindex, nofollow"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    if !own {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    r
}

#[derive(Deserialize)]
struct Join {
    k: String,
    me: String,
}

async fn ws(
    State(s): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<Join>,
    up: WebSocketUpgrade,
) -> Response {
    let ip = client(&headers, peer);
    let gate = from_gate(&headers, peer);
    if q.me.len() < 8 || q.me.len() > 64 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    up.max_message_size(16 << 10).on_upgrade(move |mut socket| async move {
        let seat = find(&s, &q.k, &ip).and_then(|(n, name)| Ok((n, name, s.remotes.enter(n, &q.me, gate)?)));
        match seat {
            Ok((n, name, (conn, end))) => {
                tracing::info!("remote panel {n} ({name}) opened from {ip}");
                let why = session(&s, &mut socket, n, &q.k, conn, end).await;
                s.remotes.exit(n, conn);
                tracing::info!("remote panel {n} ({name}) closed{}", why.map(|w| format!(": {w}")).unwrap_or_default());
                if let Some(w) = why {
                    let _ = socket.send(said("end", json!({ "why": w }))).await;
                }
            }
            Err(why) => drop(socket.send(said("end", json!({ "why": why }))).await),
        }
        let _ = socket.send(Message::Close(None)).await;
    })
}

fn said(t: &str, mut v: Value) -> Message {
    v["t"] = json!(t);
    Message::Text(v.to_string().into())
}

/// L'état du panel, sans les partylines qui ne sont pas sur ses touches.
fn view(s: &App, panel: u32) -> Value {
    let mut v = s.hub.view(panel);
    if v["gone"].is_null() {
        v["partylines"] = json!([]);
    }
    v
}

/// Un panel ouvert à distance, jusqu'à ce qu'on le ferme (None) ou qu'on le coupe (pourquoi).
async fn session(
    s: &Arc<App>,
    socket: &mut WebSocket,
    panel: u32,
    token: &str,
    conn: u64,
    mut end: watch::Receiver<Option<&'static str>>,
) -> Option<&'static str> {
    let (client, mut audio) = s.hub.join(panel, "À distance");
    let mut ver = s.hub.subscribe();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let (mut last, mut last_lv) = (Value::Null, Value::Null);
    let (mut bytes, mut ticks, mut heard, t0) = (0usize, 0u32, Instant::now(), Instant::now());
    let why = loop {
        let out = tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break None };
                heard = Instant::now();
                match m {
                    Message::Binary(b) if b.first() == Some(&1) && b.len() <= 1 + 2 * 4800 => {
                        bytes += b.len();
                        client.mic.lock().unwrap().push(&mix::from_pcm16(&b[1..]));
                        None
                    }
                    Message::Text(t) => match serde_json::from_str::<Cmd>(&t) {
                        // Les partylines ne s'ouvrent que par ses touches.
                        Ok(Cmd::PlTalk { .. } | Cmd::PlListen { .. }) | Err(_) => None,
                        Ok(c) => s.hub.command(panel, c, true).err().map(|e| said("error", json!({ "error": e }))),
                    },
                    Message::Pong(p) => {
                        if let Some(at) = <[u8; 8]>::try_from(&p[..]).ok().map(u64::from_be_bytes) {
                            let ms = (t0.elapsed().as_micros() as u64).saturating_sub(at) as f32 / 1000.0;
                            s.remotes.measure(panel, conn, None, Some(ms));
                        }
                        None
                    }
                    Message::Close(_) => break None,
                    _ => None,
                }
            }
            Some(pcm) = audio.recv() => {
                bytes += pcm.len();
                Some(Message::Binary(pcm.into()))
            }
            r = end.changed() => match *end.borrow() {
                Some(w) => break Some(w),
                None if r.is_err() => break Some("cut"),
                None => None,
            },
            r = ver.changed() => {
                if r.is_err() {
                    break None;
                }
                let v = view(s, panel);
                (v != last).then(|| {
                    last = v.clone();
                    said("state", v)
                })
            }
            _ = tick.tick() => {
                ticks += 1;
                if heard.elapsed() > SILENT {
                    break None;
                }
                if ticks == 1 {
                    last = view(s, panel);
                    Some(said("state", last.clone()))
                } else if ticks.is_multiple_of(20) {
                    // Coupé des réglages, renuméroté, supprimé : son adresse n'est plus la bonne.
                    if s.hub.config().settings.panel(panel).is_none_or(|p| p.remote != token) {
                        break Some("cut");
                    }
                    s.remotes.measure(panel, conn, Some(bytes as f32 * 8.0 / 2000.0), None);
                    bytes = 0;
                    Some(Message::Ping((t0.elapsed().as_micros() as u64).to_be_bytes().to_vec().into()))
                } else {
                    let lv = json!({ "lv": s.hub.levels(panel)["lv"].take() });
                    (lv != last_lv).then(|| {
                        last_lv = lv.clone();
                        said("lv", lv)
                    })
                }
            }
        };
        if let Some(m) = out {
            // Un réseau qui ne prend plus rien : on ne l'attend pas indéfiniment.
            match tokio::time::timeout(SILENT, socket.send(m)).await {
                Ok(Ok(())) => {}
                _ => break None,
            }
        }
    };
    s.hub.leave(client.id);
    why
}

/* ---------- Pour le Core (Gate) ---------- */

/// Seulement le Core, sur cette machine : ni une personne, ni quelqu'un de dehors.
fn core_only(peer: SocketAddr, h: &HeaderMap) -> Result<(), StatusCode> {
    let relayed = ["x-strata-user-id", "x-strata-gate", "x-forwarded-for", "x-forwarded-host"].iter().any(|k| h.contains_key(*k));
    if loopback(peer) && !relayed {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}

/// Qui passe par Gate ; le son va par la page elle-même, sans port à porter.
async fn for_core(
    State(s): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    core_only(peer, &headers)?;
    let cfg = s.hub.config();
    let live = s.remotes.live.lock().unwrap();
    let sessions: Vec<Value> = live
        .iter()
        .filter(|(_, l)| l.gate)
        .map(|(n, l)| {
            let name = cfg.settings.panel(*n).map(|p| p.name.clone()).unwrap_or_default();
            json!({ "id": n.to_string(), "name": name, "since": l.since, "kbps": l.kbps, "ms": l.ms })
        })
        .collect();
    Ok(Json(json!({ "udp": null, "tcp": null, "sessions": sessions })))
}

#[derive(Deserialize)]
struct Cut {
    id: String,
}

async fn cut_by_core(
    State(s): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(c): Json<Cut>,
) -> Result<StatusCode, StatusCode> {
    core_only(peer, &headers)?;
    s.remotes.cut(c.id.parse().map_err(|_| StatusCode::NOT_FOUND)?);
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_and_never_twice() {
        let l: std::collections::BTreeSet<String> = (0..200).map(|_| token()).collect();
        assert!(l.len() == 200 && l.iter().all(|t| t.len() == 16 && t.chars().all(|c| c.is_ascii_alphanumeric())));
    }

    #[test]
    fn one_person_at_a_time() {
        let g = Remotes::default();
        let (a, mut end) = g.enter(7, "phone-aaaa", true).unwrap();
        assert_eq!(g.enter(7, "phone-bbbb", true).err(), Some("busy"));
        // Le même téléphone revient : l'ancienne connexion s'efface.
        let (b, _e) = g.enter(7, "phone-aaaa", true).unwrap();
        assert_eq!(*end.borrow_and_update(), Some("moved"));
        g.exit(7, a);
        assert!(g.since(7).is_some(), "the old connection does not free the new one");
        g.exit(7, b);
        assert!(g.since(7).is_none());
        g.enter(7, "phone-bbbb", true).unwrap();
        assert!(g.cut(7) && !g.cut(7));
    }

    #[test]
    fn guessing_stops() {
        let g = Remotes::default();
        for _ in 0..TRIES {
            assert!(!g.too_many("198.51.100.4"));
            g.wrong("198.51.100.4");
        }
        assert!(g.too_many("198.51.100.4") && !g.too_many("198.51.100.5"));
    }

    #[test]
    fn only_the_core_asks_who_is_there() {
        let lo: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let mut h = HeaderMap::new();
        assert!(core_only(lo, &h).is_ok() && core_only("10.0.0.4:9".parse().unwrap(), &h).is_err());
        h.insert("x-forwarded-for", "10.0.0.1, 198.51.100.4".parse().unwrap());
        assert!(core_only(lo, &h).is_err());
        assert_eq!(client(&h, lo), "198.51.100.4");
        assert_eq!(client(&h, "10.0.0.4:9".parse().unwrap()), "10.0.0.4");
    }
}
