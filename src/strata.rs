//! Ce qu'Intercom dit au Core : ses réglages (`GET /strata/settings` : quatre onglets, chacun une
//! page d'Intercom, voir `setup.rs`), ses entrées (`/strata/inputs` : ce que chaque port reçoit de la matrice, le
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
use serde_json::{json, Value};
use std::sync::Arc;

use crate::{
    blocking,
    config::Port,
    core::{sent_flow, sound_of, source_of},
    user::User,
    ApiResult, App,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/strata/settings", get(get_settings))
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
        .map(|p| json!({ "id": format!("rx{}", p.number), "name": port_name(p), "source": source_of(&sources, &p.rx), "kinds": ["audio", "2110"] }))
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

/// Les réglages d'Intercom, chacun une page d'Intercom montrée dans un onglet du Core
/// (`setup.rs`).
fn doc(fr: bool) -> Value {
    let page = |id: &str, en: &str, f: &str, icon: &str, path: &str| json!({ "id": id, "name": if fr { f } else { en }, "icon": icon, "page": format!("{path}?embed=1"), "cards": [] });
    json!({ "sections": [
        page("matrice", "Matrix", "Matrice", "radio", "/matrice"),
        page("panels", "Panels", "Panels", "sliders-horizontal", "/panels"),
        page("lignes", "Lines", "Lignes", "activity", "/lignes"),
        page("touches", "Keys", "Touches", "settings", "/touches"),
        page("liaisons", "Links", "Liaisons", "settings", "/liaisons"),
    ]})
}

fn speaks_french(me: &User) -> bool {
    me.lang.is_empty() || me.lang.starts_with("fr")
}

pub fn admin(me: &User) -> ApiResult<()> {
    if me.admin {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "only the server administrators".into()))
    }
}

async fn get_settings(me: User) -> ApiResult<Json<Value>> {
    admin(&me)?;
    Ok(Json(doc(speaks_french(&me))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_of_intercom() {
        assert_eq!(input_of("rx107"), Some(Input::Rx(107)));
        assert_eq!(input_of("ifb2"), Some(Input::Program(1)));
        assert_eq!(input_of("ifb0"), None);
        assert_eq!(input_of("tx107"), None);
    }
}
