//! Ce qu'Intercom demande au Core, sur la machine (`STRATA_CORE_URL`) : le matériel partagé
//! (`/api/hardware/shared` : les flux ST 2110-30 reçus et envoyés, le domaine MXL, le PTP), les
//! sources du serveur (`/api/sources` : un programme pour les IFB), les comptes et les groupes
//! (`/api/people/shared` : à qui va un panel). Les réponses sont gardées un instant.
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type Cached = Option<(Instant, Arc<Value>)>;

/// L'en-tête qui nomme l'appli auprès du Core (ses quotas de sources s'appliquent alors).
const APP_HEADER: &str = "X-Strata-App";

fn app_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| std::env::var("STRATA_APP_ID").unwrap_or_else(|_| "intercom".into()))
}

#[derive(Default)]
struct Cache {
    shared: Cached,
    sources: Cached,
    people: Cached,
}

pub struct Core {
    base: String,
    agent: ureq::Agent,
    cache: Mutex<Cache>,
}

/// Un flux son ST 2110-30 du Core.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioFlow {
    /// Son nom MXL (`2110/<flux>`).
    pub name: String,
    pub label: String,
    pub input: bool,
    pub channels: u32,
}

impl Core {
    pub fn new(base: &str) -> Core {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(4)))
            .build()
            .into();
        Core { base: base.trim_end_matches('/').to_string(), agent, cache: Mutex::new(Cache::default()) }
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let mut res = self
            .agent
            .get(&url)
            .header(APP_HEADER, app_id())
            .call()
            .map_err(|e| format!("Core {path}: {e}"))?;
        res.body_mut()
            .with_config()
            .limit(16 << 20)
            .read_json::<Value>()
            .map_err(|e| format!("Core {path}: {e}"))
    }

    fn cached(&self, pick: fn(&mut Cache) -> &mut Cached, path: &str, keep: Duration) -> Result<Arc<Value>, String> {
        if let Some((t, v)) = pick(&mut self.cache.lock().unwrap()) {
            if t.elapsed() < keep {
                return Ok(v.clone());
            }
        }
        let v = Arc::new(self.get(path)?);
        *pick(&mut self.cache.lock().unwrap()) = Some((Instant::now(), v.clone()));
        Ok(v)
    }

    /// Oublie ce qui est gardé (le Core a changé quelque chose pour Intercom).
    pub fn forget(&self) {
        *self.cache.lock().unwrap() = Cache::default();
    }

    /// Le matériel partagé du serveur (gardé 5 s).
    pub fn shared(&self) -> Result<Arc<Value>, String> {
        self.cached(|c| &mut c.shared, "/api/hardware/shared", Duration::from_secs(5))
    }

    /// Les sources du serveur (gardées 5 s).
    pub fn sources(&self) -> Result<Arc<Value>, String> {
        self.cached(|c| &mut c.sources, "/api/sources", Duration::from_secs(5))
    }

    /// Les comptes et les groupes (gardés 30 s).
    pub fn people(&self) -> Result<Arc<Value>, String> {
        self.cached(|c| &mut c.people, "/api/people/shared", Duration::from_secs(30))
    }

    /// Les flux son ST 2110-30 du Core (reçus et envoyés).
    pub fn audio_flows(&self) -> Vec<AudioFlow> {
        let Ok(v) = self.shared() else { return Vec::new() };
        audio_flows(&v)
    }

    /// Le domaine MXL du serveur.
    pub fn mxl_domain(&self) -> Option<String> {
        self.shared().ok()?["mxl"]["domain"].as_str().map(str::to_string)
    }
}

/// Les flux son de `/api/hardware/shared`.
pub fn audio_flows(shared: &Value) -> Vec<AudioFlow> {
    shared["flows"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|f| f["essence"] == "audio")
                .filter_map(|f| {
                    let id = f["id"].as_str()?;
                    let name = f["name"].as_str().unwrap_or(id);
                    let label = match f["label"].as_str().filter(|l| !l.is_empty()) {
                        Some(l) => format!("{name} · {l}"),
                        None => name.to_string(),
                    };
                    Some(AudioFlow {
                        name: format!("2110/{id}"),
                        label,
                        input: f["direction"] != "output",
                        channels: f["channels"].as_u64().unwrap_or(2).max(1) as u32,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Les sons des sources du serveur (`/api/sources`) : nom MXL et libellé.
pub fn source_sounds(sources: &Value) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for s in sources["sources"].as_array().into_iter().flatten() {
        if s["way"] == "out" {
            continue;
        }
        let label = s["label"].as_str().or(s["key"].as_str()).unwrap_or_default();
        let sounds: Vec<&str> = s["audio"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).collect();
        for (i, a) in sounds.iter().enumerate() {
            let l = if sounds.len() > 1 { format!("{label} · {}", i + 1) } else { label.to_string() };
            v.push((a.to_string(), l));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn flows_of_the_core() {
        let shared = json!({ "flows": [
            { "id": "odin-rx", "name": "ODIN → Strata", "direction": "input", "essence": "audio", "channels": 8 },
            { "id": "odin-tx", "name": "Strata → ODIN", "direction": "output", "essence": "audio", "label": "ordres" },
            { "id": "cam", "name": "CAM", "direction": "input", "essence": "video" },
        ]});
        let f = audio_flows(&shared);
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].name.as_str(), f[0].input, f[0].channels), ("2110/odin-rx", true, 8));
        assert_eq!((f[1].label.as_str(), f[1].input, f[1].channels), ("Strata → ODIN · ordres", false, 2));
        let s = json!({ "sources": [
            { "key": "2110in/pgm", "label": "PGM", "way": "in", "audio": ["2110/pgm-a", "2110/pgm-a2"] },
            { "key": "x", "label": "X", "way": "out", "audio": ["2110/x"] },
        ]});
        assert_eq!(source_sounds(&s), vec![("2110/pgm-a".into(), "PGM · 1".into()), ("2110/pgm-a2".into(), "PGM · 2".into())]);
    }
}
