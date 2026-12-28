//! Strata Intercom : des panels d'ordres virtuels dans le navigateur (bureau et téléphone),
//! reliés à une matrice RTS ODIN en ST 2110-30. Chaque panel a son port de la ODIN (un
//! canal 4 fils : un flux reçu, un flux envoyé, par le Core) ; ses touches (parler, écouter vers
//! d'autres ports, d'autres panels, des partylines, des IFB) sont routées ici. Un plugin derrière
//! le Core (docs/APPLIS.md du Core) : il écoute sur `STRATA_APP_BIND`, le Core le relaie et dit qui
//! est connecté.
mod api;
mod config;
mod core;
mod engine;
mod hub;
mod mix;
mod pace;
mod remote;
mod routing;
mod rt;
mod setup;
mod strata;
mod user;

use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use strata_mxl::Mxl;
use user::User;

use config::{Keys, Settings};

pub type ApiResult<T> = Result<T, (StatusCode, String)>;

/// Du travail bloquant (appels au Core) hors des fils d'axum.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

pub struct App {
    pub data_dir: PathBuf,
    pub core: core::Core,
    pub hub: hub::Hub,
    /// Les écritures des réglages et des touches, une à la fois.
    write: Mutex<()>,
    mxl: Mutex<Option<Arc<Mxl>>>,
    /// Le domaine MXL déjà essayé sans succès.
    failed: Mutex<Option<String>>,
    /// Les panels ouverts à distance.
    pub remotes: remote::Remotes,
}

impl App {
    /// MXL, ouvert au premier besoin sur le domaine que donne le Core (ou `STRATA_MXL_DOMAIN`).
    pub fn mxl(&self) -> Option<Arc<Mxl>> {
        let mut m = self.mxl.lock().unwrap();
        if m.is_none() {
            let domain = std::env::var("STRATA_MXL_DOMAIN")
                .ok()
                .filter(|d| !d.is_empty())
                .or_else(|| self.core.mxl_domain())?;
            if self.failed.lock().unwrap().as_deref() == Some(domain.as_str()) {
                return None;
            }
            match Mxl::open_at(Path::new(&domain)) {
                Ok(x) => {
                    tracing::info!("MXL {} on {domain}", x.version);
                    *m = Some(Arc::new(x));
                }
                Err(e) => {
                    tracing::warn!("WARN MXL: {e}");
                    *self.failed.lock().unwrap() = Some(domain);
                }
            }
        }
        m.clone()
    }

    /// Les réglages changés par `f` (true : changés), gardés ; lus et écrits d'un tenant.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings) -> bool) -> std::io::Result<bool> {
        let _w = self.write.lock().unwrap();
        let cfg = self.hub.config();
        let mut s = cfg.settings.clone();
        if !f(&mut s) {
            return Ok(false);
        }
        s.clamp();
        s.save(&self.data_dir)?;
        self.hub.set_config(s, cfg.keys.clone());
        Ok(true)
    }

    /// Les réglages et les touches changés ensemble par `f`, gardés d'un tenant ; une erreur ne
    /// change rien.
    pub fn edit<T>(&self, f: impl FnOnce(&mut Settings, &mut Keys) -> Result<T, String>) -> Result<T, String> {
        let _w = self.write.lock().unwrap();
        let cfg = self.hub.config();
        let (mut s, mut keys) = (cfg.settings.clone(), cfg.keys.clone());
        let r = f(&mut s, &mut keys)?;
        s.clamp();
        if s != cfg.settings {
            s.save(&self.data_dir).map_err(|e| e.to_string())?;
        }
        if keys != cfg.keys {
            keys.save(&self.data_dir).map_err(|e| e.to_string())?;
        }
        self.hub.set_config(s, keys);
        Ok(r)
    }

    /// Voit-elle Intercom ? Tous ceux que le Core laisse passer, avec le droit d'accès s'il le dit.
    pub fn access(&self, u: &User) -> bool {
        u.rights.is_none() || u.can("intercom.access")
    }
}

#[derive(rust_embed::RustEmbed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Web;

/// L'interface : les fichiers construits (`web/dist`), `index.html` pour toute autre adresse.
async fn web(uri: Uri) -> Response {
    file(uri.path().trim_start_matches('/'))
}

/// Un fichier construit ; `index.html` s'il n'existe pas.
pub fn file(path: &str) -> Response {
    let (file, path) = match Web::get(path) {
        Some(f) if !path.is_empty() => (f, path.to_string()),
        _ => match Web::get("index.html") {
            Some(f) => (f, "index.html".to_string()),
            None => return (StatusCode::NOT_FOUND, "the interface is not built (web/dist)").into_response(),
        },
    };
    let mime = mime_guess::from_path(&path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, mime.as_ref().to_string()), (header::CACHE_CONTROL, cache.to_string())], file.data)
        .into_response()
}

/// Qui est connecté, ce qu'il peut faire, le serveur.
async fn me(State(s): State<Arc<App>>, headers: HeaderMap, me: User) -> Json<Value> {
    let rights = json!({
        "access": s.access(&me),
        "talk": me.can("intercom.talk"),
        "keys": me.can("intercom.keys"),
        "keysAll": me.can("intercom.keys.all"),
        "routing": me.can("intercom.routing"),
        "panels": me.can("intercom.panels"),
        "lines": me.can("intercom.lines"),
    });
    let s2 = s.clone();
    let tz = blocking(move || s2.core.shared().ok().and_then(|v| v["clock"]["timezone"].as_str().map(str::to_string)))
        .await
        .ok()
        .flatten();
    Json(json!({
        "user": me,
        "rights": rights,
        "version": env!("CARGO_PKG_VERSION"),
        "server": std::env::var("STRATA_SERVER_NAME").unwrap_or_default(),
        "timezone": tz,
        "now": hub::now_ms(),
        "cockpit": headers.get("x-strata-cockpit").and_then(|v| v.to_str().ok()),
    }))
}

/// Le cockpit demande si quelqu'un voit Intercom : ceux qui ont le droit d'accès.
async fn access(State(s): State<Arc<App>>, me: User) -> Json<Value> {
    Json(json!({ "access": s.access(&me) }))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_ansi(false)
        .init();
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("strata-intercom {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let bind = std::env::var("STRATA_APP_BIND").unwrap_or_else(|_| "127.0.0.1:8108".into());
    let data_dir = PathBuf::from(std::env::var("STRATA_APP_DATA").unwrap_or_else(|_| "data".into()));
    let core_url = std::env::var("STRATA_CORE_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".into());
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        tracing::error!("ERROR cannot create {}: {e}", data_dir.display());
    }
    let app = Arc::new(App {
        data_dir: data_dir.clone(),
        core: core::Core::new(&core_url),
        hub: hub::Hub::new(Settings::load(&data_dir), Keys::load(&data_dir)),
        write: Mutex::new(()),
        mxl: Mutex::new(None),
        failed: Mutex::new(None),
        remotes: Default::default(),
    });
    tracing::info!("Strata Intercom {} on {bind}, Core {core_url}", env!("CARGO_PKG_VERSION"));
    {
        let a = app.clone();
        std::thread::Builder::new()
            .name("intercom-audio".into())
            .spawn(move || engine::run(a))
            .expect("audio thread");
    }
    {
        // Ce que chaque port envoie à la matrice : la sortie que le Core lui donne.
        let a = app.clone();
        std::thread::Builder::new()
            .name("intercom-outputs".into())
            .spawn(move || loop {
                strata::follow_outputs(&a);
                std::thread::sleep(std::time::Duration::from_secs(3));
            })
            .expect("outputs thread");
    }
    {
        // L'adresse des panels à distance : celle de Strata Gate, dite par le Core.
        let a = app.clone();
        std::thread::Builder::new().name("intercom-gate".into()).spawn(move || remote::follow(a)).expect("gate thread");
    }
    let router = Router::new()
        .route("/strata/access", get(access))
        .route("/api/me", get(me))
        .merge(strata::routes())
        .merge(api::routes())
        .merge(setup::routes())
        .merge(remote::routes())
        .fallback(web)
        .with_state(app.clone());
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("ERROR cannot listen on {bind}: {e}");
            std::process::exit(1);
        }
    };
    let shutdown = async {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    };
    let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(shutdown).await;
    tracing::info!("Strata Intercom stopped");
}
