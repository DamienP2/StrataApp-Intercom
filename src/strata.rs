//! Ce qu'Intercom dit au Core : ses réglages (`GET/PUT /strata/settings` : la matrice et ses
//! canaux, les panels, les partylines et les IFB ; les touches dans un onglet qui montre la page
//! d'Intercom), ses entrées (`/strata/inputs` : ce que chaque port reçoit de la matrice, le
//! programme de chaque IFB) et ses canaux de sortie (`/strata/outputs` : un par port, le flux
//! envoyé à la matrice), routés seulement dans le Core (Flux › Gestion des flux), et le Core qui
//! dit que ses réglages pour Intercom ont changé.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;

use crate::{
    blocking,
    config::{Ifb, PanelDef, Partyline, Port, Settings},
    core::{sent_flow, sound_of, source_of},
    user::User,
    ApiResult, App,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/strata/settings", get(get_settings).put(put_settings))
        .route("/strata/changed", post(changed))
        .route("/strata/inputs", get(inputs))
        .route("/strata/inputs/{id}", put(set_input))
        .route("/strata/outputs", get(outputs))
}

async fn changed(State(s): State<Arc<App>>) -> StatusCode {
    s.core.forget();
    // Une sortie donnée ou reprise à un port : suivie tout de suite.
    let a = s.clone();
    let _ = blocking(move || follow_outputs(&a)).await;
    StatusCode::NO_CONTENT
}

/// Le nom d'un port, pour le Core (« Port 107 · Panel 07 »).
fn port_name(p: &Port) -> String {
    if p.name.is_empty() {
        format!("Port {}", p.number)
    } else {
        format!("Port {} · {}", p.number, p.name)
    }
}

/// Une entrée : le port dont la matrice envoie le son (`rx<port>`), ou l'IFB dont c'est le
/// programme (`ifb<n>`, n à partir de 1).
#[derive(Debug, PartialEq)]
enum Input {
    Rx(u32),
    Program(usize),
}

fn input_of(id: &str) -> Option<Input> {
    if let Some(n) = id.strip_prefix("rx") {
        return n.parse().ok().map(Input::Rx);
    }
    let n: usize = id.strip_prefix("ifb")?.parse().ok()?;
    (n > 0).then(|| Input::Program(n - 1))
}

/// Les entrées d'Intercom : ce que reçoit chaque port, le programme de chaque IFB ; leur source
/// est routée dans le Core, Intercom la garde (le son MXL qu'il lit).
async fn inputs(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    admin(&me)?;
    let s2 = s.clone();
    let sources = blocking(move || s2.core.sources().ok()).await?.map(|v| (*v).clone()).unwrap_or(Value::Null);
    let cfg = s.hub.config();
    let set = &cfg.settings;
    let mut l: Vec<Value> = set
        .ports
        .iter()
        .map(|p| json!({ "id": format!("rx{}", p.number), "name": port_name(p), "source": source_of(&sources, &p.rx), "kinds": ["audio"] }))
        .collect();
    l.extend(set.ifbs.iter().enumerate().map(|(i, b)| {
        let name = if b.name.is_empty() { b.alias.clone() } else { format!("{} · {}", b.alias, b.name) };
        json!({ "id": format!("ifb{}", i + 1), "name": name, "source": source_of(&sources, &b.program), "kinds": ["audio"] })
    }));
    Ok(Json(json!({ "inputs": l })))
}

#[derive(Deserialize)]
struct InputPut {
    #[serde(default)]
    source: String,
}

/// Le Core route une source sur une entrée (vide : aucune) : Intercom lit son premier son.
async fn set_input(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
    Json(b): Json<InputPut>,
) -> ApiResult<StatusCode> {
    admin(&me)?;
    let which = input_of(&id).ok_or((StatusCode::NOT_FOUND, format!("no such input: {id}")))?;
    let key = b.source.trim().to_string();
    let sound = if key.is_empty() {
        String::new()
    } else {
        let s2 = s.clone();
        let sources = blocking(move || s2.core.sources()).await?.map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
        sound_of(&sources, &key).ok_or((StatusCode::BAD_REQUEST, format!("no sound in the source {key}")))?
    };
    let mut found = false;
    s.update_settings(|set| {
        let slot = match which {
            Input::Rx(n) => set.ports.iter_mut().find(|p| p.number == n).map(|p| &mut p.rx),
            Input::Program(i) => set.ifbs.get_mut(i).map(|b| &mut b.program),
        };
        let Some(slot) = slot else { return false };
        found = true;
        let changed = *slot != sound;
        *slot = sound.clone();
        changed
    })
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !found {
        return Err((StatusCode::NOT_FOUND, format!("no such input: {id}")));
    }
    tracing::info!("input {id}: {key:?} ({sound}), routed in the Core by {}", me.name);
    Ok(StatusCode::NO_CONTENT)
}

/// Les canaux de sortie : un par port, qui prend une sortie ST 2110 (le flux envoyé à la
/// matrice), donnée dans le Core. Lus par le Core, depuis la machine.
async fn outputs(State(s): State<Arc<App>>) -> Json<Value> {
    let cfg = s.hub.config();
    let l: Vec<Value> = cfg
        .settings
        .ports
        .iter()
        .map(|p| json!({ "id": p.number.to_string(), "name": port_name(p), "many": false }))
        .collect();
    Json(json!({ "channels": l }))
}

/// Ce que chaque port écrit vers la matrice (`tx`) : le flux son de la sortie ST 2110 que le Core
/// lui a donnée ; aucune : rien. Revu toutes les 3 s et quand le Core dit qu'il a changé quelque
/// chose ; le Core injoignable, rien ne change.
pub fn follow_outputs(app: &App) {
    let Ok(listed) = app.core.destinations() else { return };
    let flows = app.core.audio_flows();
    let given = |n: u32| -> Option<Option<String>> {
        let id = n.to_string();
        let Some(out) = listed.iter().filter(|d| d["channel"].as_str() == Some(id.as_str())).find_map(|d| d["id"].as_str()) else {
            return Some(None);
        };
        // Une sortie donnée dont le flux n'est pas (encore) lu : rien ne change.
        sent_flow(&flows, out).map(|f| Some(f.name.clone()))
    };
    let r = app.update_settings(|set| {
        let mut changed = false;
        for p in &mut set.ports {
            if let Some(tx) = given(p.number) {
                let tx = tx.unwrap_or_default();
                if p.tx != tx {
                    tracing::info!("port {}: sends {tx:?} (given in the Core)", p.number);
                    p.tx = tx;
                    changed = true;
                }
            }
        }
        changed
    });
    if let Err(e) = r {
        tracing::warn!("WARN settings not saved: {e}");
    }
}

/// Ce que les listes du Core proposent : les comptes et les groupes.
#[derive(Default)]
struct Choices {
    users: Vec<(String, String)>,
    groups: Vec<(String, String)>,
}

fn choices(s: &App) -> Choices {
    let people = s.core.people().ok();
    let list = |k: &str, label: &str| -> Vec<(String, String)> {
        people
            .as_ref()
            .and_then(|p| p[k].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter(|x| x["disabled"] != true)
            .filter_map(|x| {
                let id = x["id"].as_str()?;
                let name = x[label].as_str().filter(|n| !n.is_empty()).or(x["username"].as_str()).unwrap_or(id);
                Some((id.to_string(), name.to_string()))
            })
            .collect()
    };
    Choices {
        users: list("users", "name"),
        groups: list("groups", "name"),
    }
}

fn opt(value: impl ToString, label: impl ToString) -> Value {
    json!({ "value": value.to_string(), "label": label.to_string() })
}

/// Une option pour chaque valeur déjà choisie qui n'est plus proposée (gardée, montrée telle quelle).
fn keep(mut opts: Vec<Value>, used: impl Iterator<Item = String>) -> Vec<Value> {
    for u in used {
        if !u.is_empty() && !opts.iter().any(|o| o["value"] == u.as_str()) {
            opts.push(opt(&u, &u));
        }
    }
    opts
}

fn doc(s: &App, fr: bool, c: &Choices) -> Value {
    let w = |en: &'static str, f: &'static str| if fr { f } else { en };
    let set = s.hub.config().settings.clone();
    let none = || opt("", "—");
    let mut ports = vec![none()];
    ports.extend(set.ports.iter().map(|p| {
        opt(p.number, if p.name.is_empty() { p.number.to_string() } else { format!("{} · {}", p.number, p.name) })
    }));
    let mut users = vec![none()];
    users.extend(c.users.iter().map(|(id, n)| opt(id, n)));
    let users = keep(users, set.panels.iter().map(|p| p.user.clone()));
    let mut groups = vec![none()];
    groups.extend(c.groups.iter().map(|(id, n)| opt(id, n)));
    let groups = keep(groups, set.panels.iter().map(|p| p.group.clone()));
    let port = |n: u32| if n == 0 { String::new() } else { n.to_string() };
    let col = |key: &str, ty: &str, label: &str| json!({ "key": key, "type": ty, "label": label });
    let sel = |key: &str, label: &str, options: &Vec<Value>| {
        json!({ "key": key, "type": "select", "label": label, "options": options })
    };
    json!({ "sections": [
        {
            "id": "matrice",
            "name": w("Matrix", "Matrice"),
            "icon": "radio",
            "cards": [
                {
                    "title": w("Matrix", "Matrice"),
                    "icon": "radio",
                    "fields": [
                        { "key": "matrix", "type": "text", "label": w("Name", "Nom"), "value": set.matrix, "placeholder": "ODIN 1" },
                        { "key": "link", "type": "text", "label": w("Link", "Lien"), "value": set.link, "placeholder": "AES67" },
                        { "key": "vox", "type": "number", "label": w("Call threshold", "Seuil d'appel"), "value": set.vox,
                          "min": -70, "max": -10, "step": 1, "unit": "dBFS" },
                    ],
                },
                {
                    "title": w("Ports", "Ports"),
                    "icon": "radio",
                    "fields": [{
                        "key": "ports", "type": "list", "label": "",
                        "columns": [
                            col("number", "number", w("Port", "Port")),
                            col("name", "text", w("Name", "Nom")),
                            col("rxCh", "number", w("Rx channel", "Canal reçu")),
                            col("txCh", "number", w("Tx channel", "Canal envoyé")),
                        ],
                        "value": set.ports.iter().map(|p| json!({
                            "number": p.number, "name": p.name, "rxCh": p.rx_ch, "txCh": p.tx_ch,
                        })).collect::<Vec<_>>(),
                    }],
                },
            ],
        },
        {
            "id": "panels",
            "name": w("Panels", "Panels"),
            "icon": "sliders-horizontal",
            "cards": [{
                "title": w("Panels", "Panels"),
                "icon": "sliders-horizontal",
                "fields": [{
                    "key": "panels", "type": "list", "label": "",
                    "columns": [
                        col("number", "number", w("No.", "N°")),
                        col("name", "text", w("Name", "Nom")),
                        sel("port", w("Port", "Port"), &ports),
                        sel("user", w("Person", "Personne"), &users),
                        sel("group", w("Group", "Groupe"), &groups),
                    ],
                    "value": set.panels.iter().map(|p| json!({
                        "number": p.number, "name": p.name, "port": port(p.port), "user": p.user, "group": p.group,
                    })).collect::<Vec<_>>(),
                }],
            }],
        },
        {
            "id": "lignes",
            "name": w("Partylines and IFB", "Partylines et IFB"),
            "icon": "activity",
            "cards": [
                {
                    "title": "Partylines",
                    "icon": "activity",
                    "fields": [{
                        "key": "partylines", "type": "list", "label": "",
                        "columns": [
                            col("alias", "text", "Alias"),
                            col("name", "text", w("Name", "Nom")),
                            sel("port", w("Port", "Port"), &ports),
                        ],
                        "value": set.partylines.iter().map(|l| json!({
                            "alias": l.alias, "name": l.name, "port": port(l.port),
                        })).collect::<Vec<_>>(),
                    }],
                },
                {
                    "title": "IFB",
                    "icon": "activity",
                    "fields": [{
                        "key": "ifbs", "type": "list", "label": "",
                        "columns": [
                            col("alias", "text", "Alias"),
                            col("name", "text", w("Name", "Nom")),
                            col("programCh", "number", w("Program channel", "Canal du programme")),
                            sel("port", w("Port", "Port"), &ports),
                            col("dim", "number", w("Dim (dB)", "Baisse (dB)")),
                        ],
                        "value": set.ifbs.iter().map(|l| json!({
                            "alias": l.alias, "name": l.name, "programCh": l.program_ch,
                            "port": port(l.port), "dim": l.dim,
                        })).collect::<Vec<_>>(),
                    }],
                },
            ],
        },
        {
            "id": "touches",
            "name": w("Keys", "Touches"),
            "icon": "settings",
            // Les touches de chaque panel : la page d'Intercom, montrée dans l'onglet du Core.
            "page": "/touches?embed=1",
            "cards": [],
        },
    ]})
}

fn speaks_french(me: &User) -> bool {
    me.lang.is_empty() || me.lang.starts_with("fr")
}

fn admin(me: &User) -> ApiResult<()> {
    if me.admin {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "only the server administrators".into()))
    }
}

async fn get_settings(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    admin(&me)?;
    let s2 = s.clone();
    let c = blocking(move || choices(&s2)).await?;
    Ok(Json(doc(&s, speaks_french(&me), &c)))
}

#[derive(Deserialize)]
struct Put {
    #[serde(default)]
    values: Map<String, Value>,
}

/// Un nombre donné en nombre ou en texte.
fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|x| x.trim().replace(',', ".").parse().ok()))
}

fn uint(v: &Value) -> u32 {
    num(v).filter(|x| *x >= 0.0).map(|x| x.round() as u32).unwrap_or(0)
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn rows(v: &Value) -> Vec<&Map<String, Value>> {
    v.as_array().into_iter().flatten().filter_map(Value::as_object).collect()
}

/// Les valeurs changées dans le Core.
pub fn apply(set: &mut Settings, values: &Map<String, Value>) {
    let null = Value::Null;
    for (k, v) in values {
        match k.as_str() {
            "matrix" => set.matrix = text(v),
            "link" => set.link = text(v),
            "vox" => set.vox = num(v).unwrap_or(-40.0) as f32,
            "ports" => {
                // Ce qu'un port reçoit et envoie est routé dans le Core : gardé, d'après son numéro.
                let before = std::mem::take(&mut set.ports);
                set.ports = rows(v)
                    .into_iter()
                    .map(|r| {
                        let g = |k: &str| r.get(k).unwrap_or(&null);
                        let number = uint(g("number"));
                        let old = before.iter().find(|p| p.number == number);
                        Port {
                            number,
                            name: text(g("name")),
                            rx: old.map(|p| p.rx.clone()).unwrap_or_default(),
                            rx_ch: uint(g("rxCh")),
                            tx: old.map(|p| p.tx.clone()).unwrap_or_default(),
                            tx_ch: uint(g("txCh")),
                        }
                    })
                    .collect()
            }
            "panels" => {
                set.panels = rows(v)
                    .into_iter()
                    .map(|r| {
                        let g = |k: &str| r.get(k).unwrap_or(&null);
                        PanelDef {
                            number: uint(g("number")),
                            name: text(g("name")),
                            port: uint(g("port")),
                            user: text(g("user")),
                            group: text(g("group")),
                        }
                    })
                    .collect()
            }
            "partylines" => {
                set.partylines = rows(v)
                    .into_iter()
                    .map(|r| {
                        let g = |k: &str| r.get(k).unwrap_or(&null);
                        Partyline { alias: text(g("alias")), name: text(g("name")), port: uint(g("port")) }
                    })
                    .collect()
            }
            "ifbs" => {
                // Le programme est routé dans le Core : gardé, d'après l'alias (sinon la place).
                let before = std::mem::take(&mut set.ifbs);
                set.ifbs = rows(v)
                    .into_iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let g = |k: &str| r.get(k).unwrap_or(&null);
                        let alias = text(g("alias"));
                        let old = before.iter().find(|b| b.alias == alias).or_else(|| before.get(i));
                        Ifb {
                            alias,
                            name: text(g("name")),
                            program: old.map(|b| b.program.clone()).unwrap_or_default(),
                            program_ch: uint(g("programCh")),
                            port: uint(g("port")),
                            dim: num(g("dim")).unwrap_or(-20.0) as f32,
                        }
                    })
                    .collect()
            }
            _ => {}
        }
    }
    set.clamp();
}

async fn put_settings(State(s): State<Arc<App>>, me: User, Json(b): Json<Put>) -> ApiResult<Json<Value>> {
    admin(&me)?;
    let mut set = s.hub.config().settings.clone();
    apply(&mut set, &b.values);
    s.set_settings(set).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    tracing::info!("settings changed by {} (in the Core)", me.name);
    let s2 = s.clone();
    let c = blocking(move || choices(&s2)).await?;
    Ok(Json(doc(&s, speaks_french(&me), &c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_from_the_core() {
        let mut set = Settings {
            ports: vec![Port { number: 107, rx: "2110/odin-rx".into(), tx: "2110/odin-tx".into(), ..Default::default() }],
            ifbs: vec![Ifb { alias: "IFB 1".into(), program: "2110/pgm".into(), ..Default::default() }],
            ..Default::default()
        };
        let v = json!({
            "matrix": " ODIN 2 ",
            "vox": "-35",
            "ports": [
                { "number": "107", "name": "Panel 07", "rx": "ignoré", "rxCh": 1, "txCh": "2" },
                { "number": 108, "name": "Panel 08" },
            ],
            "panels": [{ "number": 7, "name": "Réalisation", "port": "107", "user": "u1", "group": "" }],
            "partylines": [{ "alias": "PL 1", "name": "Réal", "port": "" }],
            "ifbs": [{ "alias": "IFB 1", "programCh": "", "port": "108", "dim": "-15" }],
        });
        apply(&mut set, v.as_object().unwrap());
        assert_eq!(set.matrix, "ODIN 2");
        assert_eq!(set.vox, -35.0);
        assert_eq!(set.ports.len(), 2);
        assert_eq!((set.ports[0].number, set.ports[0].tx_ch), (107, 2));
        assert_eq!(set.ports[1].rx_ch, 1);
        assert_eq!((set.panels[0].port, set.panels[0].user.as_str()), (107, "u1"));
        assert_eq!(set.partylines[0].port, 0);
        assert_eq!((set.ifbs[0].port, set.ifbs[0].program_ch, set.ifbs[0].dim), (108, 1, -15.0));
        // Routés dans le Core : gardés.
        assert_eq!((set.ports[0].rx.as_str(), set.ports[0].tx.as_str()), ("2110/odin-rx", "2110/odin-tx"));
        assert_eq!((set.ports[1].rx.as_str(), set.ifbs[0].program.as_str()), ("", "2110/pgm"));
    }

    #[test]
    fn inputs_of_intercom() {
        assert_eq!(input_of("rx107"), Some(Input::Rx(107)));
        assert_eq!(input_of("ifb2"), Some(Input::Program(1)));
        assert_eq!(input_of("ifb0"), None);
        assert_eq!(input_of("tx107"), None);
    }
}
