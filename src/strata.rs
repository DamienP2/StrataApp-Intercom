//! Ce qu'Intercom dit au Core : ses réglages (`GET/PUT /strata/settings` : la matrice et ses
//! canaux, les panels, les partylines et les IFB ; les touches dans un onglet qui montre la page
//! d'Intercom), et le Core qui dit que ses réglages pour Intercom ont changé.
use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;

use crate::{
    blocking,
    config::{Ifb, PanelDef, Partyline, Port, Settings},
    core::{source_sounds, AudioFlow},
    user::User,
    ApiResult, App,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/strata/settings", get(get_settings).put(put_settings))
        .route("/strata/changed", post(changed))
}

async fn changed(State(s): State<Arc<App>>) -> StatusCode {
    s.core.forget();
    StatusCode::NO_CONTENT
}

/// Ce que les listes du Core proposent : les flux, les ports, les comptes et les groupes.
#[derive(Default)]
struct Choices {
    flows: Vec<AudioFlow>,
    sounds: Vec<(String, String)>,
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
        flows: s.core.audio_flows(),
        sounds: s.core.sources().map(|v| source_sounds(&v)).unwrap_or_default(),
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
    let rx: Vec<Value> = keep(
        c.flows.iter().filter(|f| f.input).map(|f| opt(&f.name, format!("{} ({} c.)", f.label, f.channels))).collect(),
        set.ports.iter().map(|p| p.rx.clone()),
    );
    let tx: Vec<Value> = keep(
        c.flows.iter().filter(|f| !f.input).map(|f| opt(&f.name, format!("{} ({} c.)", f.label, f.channels))).collect(),
        set.ports.iter().map(|p| p.tx.clone()),
    );
    let mut program: Vec<Value> = vec![none()];
    for f in c.flows.iter().filter(|f| f.input) {
        program.push(opt(&f.name, &f.label));
    }
    for (n, l) in &c.sounds {
        if !program.iter().any(|o| o["value"] == n.as_str()) {
            program.push(opt(n, l));
        }
    }
    let program = keep(program, set.ifbs.iter().map(|i| i.program.clone()));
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
                            sel("rx", w("From the matrix", "Depuis la matrice"), &rx),
                            col("rxCh", "number", w("Channel", "Canal")),
                            sel("tx", w("To the matrix", "Vers la matrice"), &tx),
                            col("txCh", "number", w("Channel", "Canal")),
                        ],
                        "value": set.ports.iter().map(|p| json!({
                            "number": p.number, "name": p.name, "rx": p.rx, "rxCh": p.rx_ch, "tx": p.tx, "txCh": p.tx_ch,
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
                            sel("program", w("Program", "Programme"), &program),
                            col("programCh", "number", w("Channel", "Canal")),
                            sel("port", w("Port", "Port"), &ports),
                            col("dim", "number", w("Dim (dB)", "Baisse (dB)")),
                        ],
                        "value": set.ifbs.iter().map(|l| json!({
                            "alias": l.alias, "name": l.name, "program": l.program, "programCh": l.program_ch,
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
                set.ports = rows(v)
                    .into_iter()
                    .map(|r| {
                        let g = |k: &str| r.get(k).unwrap_or(&null);
                        Port {
                            number: uint(g("number")),
                            name: text(g("name")),
                            rx: text(g("rx")),
                            rx_ch: uint(g("rxCh")),
                            tx: text(g("tx")),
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
                set.ifbs = rows(v)
                    .into_iter()
                    .map(|r| {
                        let g = |k: &str| r.get(k).unwrap_or(&null);
                        Ifb {
                            alias: text(g("alias")),
                            name: text(g("name")),
                            program: text(g("program")),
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
        let mut set = Settings::default();
        let v = json!({
            "matrix": " ODIN 2 ",
            "vox": "-35",
            "ports": [
                { "number": "107", "name": "Panel 07", "rx": "2110/odin-rx", "rxCh": 1, "tx": "2110/odin-tx", "txCh": "2" },
                { "number": 108, "name": "Panel 08" },
            ],
            "panels": [{ "number": 7, "name": "Réalisation", "port": "107", "user": "u1", "group": "" }],
            "partylines": [{ "alias": "PL 1", "name": "Réal", "port": "" }],
            "ifbs": [{ "alias": "IFB 1", "program": "2110/pgm", "programCh": "", "port": "108", "dim": "-15" }],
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
    }
}
