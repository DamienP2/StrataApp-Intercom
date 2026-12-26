//! L'état vivant des panels : les touches parler et écouter de chacun, son micro coupé, ses
//! appels et leur journal, les navigateurs ouverts sur lui. Chaque changement refait le routage
//! (lu par le moteur du son à chaque bloc) et prévient les navigateurs.
//!
//! Un appel, c'est quelqu'un qui parle à ce panel : un autre panel qui lui parle (entendu tout de
//! suite), ou un port de la ODIN dont le son passe le seuil (`vox`) — son port à lui, ou celui
//! d'une de ses touches qu'il n'écoute pas. L'appel est « en cours » tant que l'appelant parle,
//! « répondu » si on lui a parlé (ou, pour un port, si on l'a écouté) entre-temps, « manqué »
//! sinon. La touche de l'appelant clignote jusqu'à la réponse.
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::{Arc, Mutex, RwLock},
};
use tokio::sync::{mpsc, watch};

use crate::{
    config::{Key, Keys, Settings, Target, KEYS, PAGES},
    mix::{db, Jitter},
    routing::{self, In, PanelLive, Routes},
};

/// Les réglages du moment.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub settings: Settings,
    pub keys: Keys,
}

impl Config {
    /// La touche d'un panel.
    pub fn key(&self, panel: u32, slot: usize) -> Option<&Key> {
        self.keys.get(panel, slot)
    }
}

/// Un navigateur ouvert sur un panel.
pub struct Client {
    pub id: u64,
    pub panel: u32,
    /// Qui l'a ouvert (son nom affiché).
    pub who: String,
    /// Son micro, en attente du prochain bloc.
    pub mic: Mutex<Jitter>,
    /// Le son de son haut-parleur (PCM 16 bits, un bloc par message).
    pub out: mpsc::Sender<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Active,
    Answered,
    Missed,
}

#[derive(Clone, Debug)]
pub struct Call {
    pub from: Target,
    pub alias: String,
    /// Son début (ms depuis 1970).
    pub at: u64,
    pub state: CallState,
    pub answered: bool,
}

#[derive(Default, Debug)]
struct PanelRt {
    /// Les places dont la touche parle, ou écoute.
    talk: BTreeSet<usize>,
    listen: BTreeSet<usize>,
    /// Parler ou écouter sans touche (l'onglet Partylines, la liste « En cours »).
    talk_x: BTreeSet<Target>,
    listen_x: BTreeSet<Target>,
    /// Il répond au dernier appelant.
    reply: bool,
    muted: bool,
    /// Le journal des appels, le plus récent d'abord.
    calls: VecDeque<Call>,
}

/// L'état de la matrice : ses ports reçus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Matrix {
    /// Aucun port réglé.
    #[default]
    Off,
    /// Tous les flux reçus arrivent.
    Ok,
    /// Une partie.
    Partial,
    /// Aucun.
    Down,
}

impl Matrix {
    fn name(self) -> &'static str {
        match self {
            Matrix::Off => "off",
            Matrix::Ok => "ok",
            Matrix::Partial => "partial",
            Matrix::Down => "down",
        }
    }
}

#[derive(Default)]
struct Inner {
    panels: BTreeMap<u32, PanelRt>,
    clients: BTreeMap<u64, Arc<Client>>,
    next: u64,
    /// Les ports qui appellent (leur son passe le seuil).
    vox: BTreeSet<u32>,
    matrix: Matrix,
}

/// Ce qu'un navigateur demande.
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Cmd {
    Talk { slot: usize, on: bool },
    Listen { slot: usize, on: bool },
    /// Répondre à l'appel d'une touche : lui parler (et l'écouter, pour un port).
    Answer { slot: usize },
    /// Parler au dernier appelant.
    Reply { on: bool },
    Mute { on: bool },
    /// Plus aucune écoute.
    AllOff,
    PlTalk { alias: String, on: bool },
    PlListen { alias: String, on: bool },
    /// Parler à une cible, l'écouter, quelle que soit la touche (la liste « En cours »).
    TargetTalk { target: Target, on: bool },
    TargetListen { target: Target, on: bool },
}

const LOG: usize = 20;

pub struct Hub {
    cfg: RwLock<Arc<Config>>,
    inner: Mutex<Inner>,
    routes: RwLock<Arc<Routes>>,
    version: watch::Sender<u64>,
    /// Les crêtes de chaque entrée (linéaires), à jour dix fois par seconde.
    levels: Mutex<HashMap<In, f32>>,
    /// Celles de ce qui part vers chaque port.
    sent: Mutex<HashMap<u32, f32>>,
    /// Les compteurs du son (retards, trous, blocs manqués), tenus par le moteur.
    pub fluidity: crate::engine::Fluidity,
}

/// Maintenant, en ms depuis 1970.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Les cibles des touches allumées qui le permettent encore (`can` : parler ou écouter).
fn targets_of(cfg: &Config, panel: u32, slots: &BTreeSet<usize>, can: fn(&Key) -> bool) -> Vec<Target> {
    slots
        .iter()
        .filter_map(|s| cfg.key(panel, *s))
        .filter(|k| can(k))
        .flat_map(|k| k.targets.iter().cloned())
        .collect()
}

fn push_unique(v: &mut Vec<Target>, t: Target) {
    if !v.contains(&t) {
        v.push(t);
    }
}

/// Ce que fait chaque panel des réglages, d'après ses touches.
fn lives(cfg: &Config, inner: &Inner) -> Vec<PanelLive> {
    let empty = PanelRt::default();
    cfg.settings
        .panels
        .iter()
        .map(|def| {
            let rt = inner.panels.get(&def.number).unwrap_or(&empty);
            let mut talks = Vec::new();
            let mut listens = Vec::new();
            for t in targets_of(cfg, def.number, &rt.talk, |k| k.can_talk).into_iter().chain(rt.talk_x.iter().cloned()) {
                push_unique(&mut talks, t);
            }
            for t in targets_of(cfg, def.number, &rt.listen, |k| k.can_listen).into_iter().chain(rt.listen_x.iter().cloned()) {
                push_unique(&mut listens, t);
            }
            if rt.reply {
                if let Some(c) = rt.calls.front() {
                    push_unique(&mut talks, c.from.clone());
                    push_unique(&mut listens, c.from.clone());
                }
            }
            let here = |t: &Target| cfg.settings.has(t) && *t != Target::Panel(def.number);
            talks.retain(|t| here(t) && cfg.keys.may(def.number, t).0);
            listens.retain(|t| here(t) && cfg.keys.may(def.number, t).1);
            PanelLive { number: def.number, home: def.port, talks, listens, muted: rt.muted }
        })
        .collect()
}

/// Le nom d'un appelant pour ce panel : l'alias de sa touche, sinon le nom de la cible.
fn caller_alias(cfg: &Config, panel: u32, from: &Target) -> String {
    let keys = cfg.keys.slots(panel);
    let one = keys.iter().flatten().find(|k| k.targets.len() == 1 && k.targets[0] == *from);
    let any = keys.iter().flatten().find(|k| k.targets.contains(from));
    one.or(any)
        .map(|k| k.alias.clone())
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| cfg.settings.alias_of(from))
}

/// Une cible coupée : les touches allumées qui la joignent s'éteignent, leurs autres cibles restent.
fn drop_target(cfg: &Config, panel: u32, t: &Target, slots: &mut BTreeSet<usize>, x: &mut BTreeSet<Target>) {
    let hit: Vec<usize> = slots.iter().copied().filter(|s| cfg.key(panel, *s).is_some_and(|k| k.targets.contains(t))).collect();
    for s in hit {
        slots.remove(&s);
        x.extend(cfg.key(panel, s).into_iter().flat_map(|k| k.targets.iter().cloned()));
    }
    x.remove(t);
}

/// Où sont passées des places allumées quand les touches changent : une touche déplacée emmène ses
/// voyants ; une place dont les cibles ont changé s'éteint (jamais un micro ouvert vers quelqu'un
/// d'autre).
fn follow(old: &Config, new: &Config, panel: u32, slots: &BTreeSet<usize>) -> BTreeSet<usize> {
    slots
        .iter()
        .filter_map(|s| {
            let k = old.key(panel, *s)?;
            let same = |c: &Config, i: usize| c.key(panel, i).is_some_and(|x| x.targets == k.targets);
            if same(new, *s) {
                return Some(*s);
            }
            (0..PAGES * KEYS).find(|i| same(new, *i) && !same(old, *i))
        })
        .collect()
}

/// Tient les appels à jour : qui appelle chaque panel maintenant.
fn update_calls(cfg: &Config, inner: &mut Inner, lives: &[PanelLive]) {
    for p in lives {
        let mut callers: BTreeSet<Target> = lives
            .iter()
            .filter(|q| q.number != p.number && q.talks.contains(&Target::Panel(p.number)))
            .map(|q| Target::Panel(q.number))
            .collect();
        let slots = cfg.keys.slots(p.number);
        for n in &inner.vox {
            let t = Target::Port(*n);
            let keyed = slots.iter().flatten().any(|k| k.targets.contains(&t));
            if *n == p.home || (keyed && !p.listens.contains(&t)) {
                callers.insert(t);
            }
        }
        let rt = inner.panels.entry(p.number).or_default();
        for c in rt.calls.iter_mut().filter(|c| c.state == CallState::Active) {
            let heard = matches!(c.from, Target::Port(n) if n != p.home) && p.listens.contains(&c.from);
            if p.talks.contains(&c.from) || heard {
                c.answered = true;
            }
            if !callers.contains(&c.from) {
                c.state = if c.answered { CallState::Answered } else { CallState::Missed };
            }
        }
        for f in callers {
            if !rt.calls.iter().any(|c| c.state == CallState::Active && c.from == f) {
                let alias = caller_alias(cfg, p.number, &f);
                rt.calls.push_front(Call { from: f, alias, at: now_ms(), state: CallState::Active, answered: false });
            }
        }
        rt.calls.truncate(LOG);
    }
}

/// Un niveau (linéaire) pour l'interface : 0 à 100, sur 60 dB.
fn level_pct(x: f32) -> u8 {
    (((db(x) + 60.0) / 60.0).clamp(0.0, 1.0) * 100.0).round() as u8
}

impl Hub {
    pub fn new(settings: Settings, keys: Keys) -> Hub {
        let hub = Hub {
            cfg: RwLock::new(Arc::new(Config { settings, keys })),
            inner: Mutex::new(Inner::default()),
            routes: RwLock::new(Arc::new(Routes::default())),
            version: watch::channel(0).0,
            levels: Mutex::new(HashMap::new()),
            sent: Mutex::new(HashMap::new()),
            fluidity: Default::default(),
        };
        hub.update(&mut hub.inner.lock().unwrap());
        hub
    }

    pub fn config(&self) -> Arc<Config> {
        self.cfg.read().unwrap().clone()
    }

    pub fn routes(&self) -> Arc<Routes> {
        self.routes.read().unwrap().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.version.subscribe()
    }

    /// Refait le routage et les appels, puis prévient les navigateurs.
    fn update(&self, inner: &mut Inner) {
        let cfg = self.config();
        let l = lives(&cfg, inner);
        update_calls(&cfg, inner, &l);
        // Les appels ont pu changer qui répond : le routage d'après eux.
        let l = lives(&cfg, inner);
        *self.routes.write().unwrap() = Arc::new(routing::routes(&cfg.settings, &l));
        self.version.send_modify(|v| *v += 1);
    }

    /// De nouveaux réglages (du Core) ou de nouvelles touches.
    pub fn set_config(&self, settings: Settings, keys: Keys) {
        let mut inner = self.inner.lock().unwrap();
        let old = self.config();
        *self.cfg.write().unwrap() = Arc::new(Config { settings, keys });
        let cfg = self.config();
        for (n, rt) in inner.panels.iter_mut() {
            rt.talk = follow(&old, &cfg, *n, &rt.talk);
            rt.listen = follow(&old, &cfg, *n, &rt.listen);
            // Un droit retiré coupe pour de bon : redonné, il ne rouvre pas le micro tout seul.
            rt.talk.retain(|s| cfg.key(*n, *s).is_some_and(|k| k.can_talk));
            rt.listen.retain(|s| cfg.key(*n, *s).is_some_and(|k| k.can_listen));
            rt.talk_x.retain(|t| cfg.keys.may(*n, t).0);
            rt.listen_x.retain(|t| cfg.keys.may(*n, t).1);
            rt.reply &= rt.calls.front().is_some_and(|c| cfg.keys.may(*n, &c.from).0);
        }
        self.update(&mut inner);
    }

    /// Un navigateur s'ouvre sur un panel : son micro, et la file de son haut-parleur.
    pub fn join(&self, panel: u32, who: &str) -> (Arc<Client>, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel(32);
        let mut inner = self.inner.lock().unwrap();
        inner.next += 1;
        let c = Arc::new(Client { id: inner.next, panel, who: who.into(), mic: Mutex::new(Jitter::default()), out: tx });
        inner.clients.insert(c.id, c.clone());
        (c, rx)
    }

    /// Il se ferme. Le dernier d'un panel coupe tout ce qu'il disait (pas de micro resté ouvert).
    pub fn leave(&self, id: u64) {
        let mut inner = self.inner.lock().unwrap();
        let Some(c) = inner.clients.remove(&id) else { return };
        if !inner.clients.values().any(|x| x.panel == c.panel) {
            if let Some(rt) = inner.panels.get_mut(&c.panel) {
                rt.talk.clear();
                rt.talk_x.clear();
                rt.reply = false;
            }
            self.update(&mut inner);
        }
    }

    pub fn clients(&self) -> Vec<Arc<Client>> {
        self.inner.lock().unwrap().clients.values().cloned().collect()
    }

    /// Les ports qui appellent maintenant (moteur du son).
    pub fn set_vox(&self, vox: BTreeSet<u32>) {
        let mut inner = self.inner.lock().unwrap();
        if inner.vox != vox {
            inner.vox = vox;
            self.update(&mut inner);
        }
    }

    pub fn set_matrix(&self, m: Matrix) {
        let mut inner = self.inner.lock().unwrap();
        if inner.matrix != m {
            inner.matrix = m;
            self.version.send_modify(|v| *v += 1);
        }
    }

    pub fn set_levels(&self, l: HashMap<In, f32>, sent: HashMap<u32, f32>) {
        *self.levels.lock().unwrap() = l;
        *self.sent.lock().unwrap() = sent;
    }

    /// Qui a ouvert ce panel, chacun une fois.
    pub fn openers(&self, panel: u32) -> Vec<String> {
        let inner = self.inner.lock().unwrap();
        inner.clients.values().filter(|c| c.panel == panel).map(|c| c.who.clone()).collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Les niveaux des réglages : ce que chaque port reçoit et envoie, chaque partyline, le
    /// programme de chaque IFB.
    pub fn all_levels(&self) -> Value {
        let cfg = self.config();
        let l = lives(&cfg, &self.inner.lock().unwrap());
        let lv = self.levels.lock().unwrap().clone();
        let sent = self.sent.lock().unwrap().clone();
        let get = |i: &In| lv.get(i).copied().unwrap_or(0.0);
        let s = &cfg.settings;
        json!({
            "rx": s.ports.iter().map(|p| level_pct(get(&In::Rx(p.number)))).collect::<Vec<_>>(),
            "tx": s.ports.iter().map(|p| level_pct(sent.get(&p.number).copied().unwrap_or(0.0))).collect::<Vec<_>>(),
            "pl": s.partylines.iter()
                .map(|p| level_pct(routing::pl_inputs(s, &l, &p.alias).iter().map(get).fold(0.0, f32::max)))
                .collect::<Vec<_>>(),
            "program": (0..s.ifbs.len()).map(|i| level_pct(get(&In::Program(i)))).collect::<Vec<_>>(),
        })
    }

    /// Ce qu'un navigateur demande pour son panel.
    pub fn command(&self, panel: u32, cmd: Cmd, can_talk: bool) -> Result<(), String> {
        let cfg = self.config();
        if cfg.settings.panel(panel).is_none() {
            return Err("no such panel".into());
        }
        let talking = matches!(
            cmd,
            Cmd::Talk { on: true, .. }
                | Cmd::Answer { .. }
                | Cmd::Reply { on: true }
                | Cmd::PlTalk { on: true, .. }
                | Cmd::TargetTalk { on: true, .. }
        );
        if talking && !can_talk {
            return Err("you cannot talk".into());
        }
        if let Cmd::PlTalk { alias, .. } | Cmd::PlListen { alias, .. } = &cmd {
            if cfg.settings.partyline(alias).is_none() {
                return Err("no such partyline".into());
            }
        }
        let key = |slot: usize| cfg.key(panel, slot).ok_or_else(|| "no such key".to_string());
        // Ce que permettent ses touches.
        let may = |t: &Target| cfg.keys.may(panel, t);
        let allowed = match &cmd {
            Cmd::Talk { slot, on: true } | Cmd::Answer { slot } => key(*slot)?.can_talk,
            Cmd::Listen { slot, on: true } => key(*slot)?.can_listen,
            Cmd::PlTalk { alias, on: true } => may(&Target::Pl(alias.clone())).0,
            Cmd::PlListen { alias, on: true } => may(&Target::Pl(alias.clone())).1,
            Cmd::TargetTalk { target, on: true } => may(target).0,
            Cmd::TargetListen { target, on: true } => may(target).1,
            _ => true,
        };
        if !allowed {
            return Err("this key does not allow it".into());
        }
        let mut inner = self.inner.lock().unwrap();
        let rt = inner.panels.entry(panel).or_default();
        match cmd {
            Cmd::Talk { slot, on } => {
                key(slot)?;
                if on {
                    rt.talk.insert(slot);
                } else {
                    rt.talk.remove(&slot);
                }
            }
            Cmd::Listen { slot, on } => {
                key(slot)?;
                if on {
                    rt.listen.insert(slot);
                } else {
                    rt.listen.remove(&slot);
                }
            }
            Cmd::Answer { slot } => {
                let k = key(slot)?;
                rt.talk.insert(slot);
                // Un port, une partyline, un IFB : on l'entend aussi (un panel s'entend déjà).
                if k.can_listen && k.targets.iter().any(|t| !matches!(t, Target::Panel(_))) {
                    rt.listen.insert(slot);
                }
            }
            Cmd::Reply { on } => {
                let ok = rt.calls.front().is_some_and(|c| may(&c.from).0);
                if on && !ok && !rt.calls.is_empty() {
                    return Err("this key does not allow it".into());
                }
                rt.reply = on && ok;
            }
            Cmd::Mute { on } => rt.muted = on,
            Cmd::AllOff => {
                rt.listen.clear();
                rt.listen_x.clear();
            }
            Cmd::PlTalk { alias, on } => {
                let t = Target::Pl(alias);
                if on {
                    rt.talk_x.insert(t);
                } else {
                    rt.talk_x.remove(&t);
                    rt.talk.retain(|s| cfg.key(panel, *s).is_none_or(|k| k.targets != [t.clone()]));
                }
            }
            Cmd::PlListen { alias, on } => {
                let t = Target::Pl(alias);
                if on {
                    rt.listen_x.insert(t);
                } else {
                    rt.listen_x.remove(&t);
                    rt.listen.retain(|s| cfg.key(panel, *s).is_none_or(|k| k.targets != [t.clone()]));
                }
            }
            Cmd::TargetTalk { target, on } => {
                if on {
                    rt.talk_x.insert(target);
                } else {
                    // La réponse au dernier appelant s'arrête aussi ; on l'entend toujours.
                    if rt.reply && rt.calls.front().is_some_and(|c| c.from == target) {
                        rt.reply = false;
                        rt.listen_x.insert(target.clone());
                    }
                    drop_target(&cfg, panel, &target, &mut rt.talk, &mut rt.talk_x);
                }
            }
            Cmd::TargetListen { target, on } => {
                if on {
                    rt.listen_x.insert(target);
                } else {
                    if rt.reply && rt.calls.front().is_some_and(|c| c.from == target) {
                        rt.reply = false;
                        rt.talk_x.insert(target.clone());
                    }
                    drop_target(&cfg, panel, &target, &mut rt.listen, &mut rt.listen_x);
                }
            }
        }
        self.update(&mut inner);
        Ok(())
    }

    /// Ce que montre un panel.
    pub fn view(&self, panel: u32) -> Value {
        let cfg = self.config();
        let Some(def) = cfg.settings.panel(panel) else { return json!({ "gone": true }) };
        let inner = self.inner.lock().unwrap();
        let l = lives(&cfg, &inner);
        let me = l.iter().find(|p| p.number == panel).cloned().unwrap_or_default();
        let empty = PanelRt::default();
        let rt = inner.panels.get(&panel).unwrap_or(&empty);
        let calling: Vec<&Target> = rt
            .calls
            .iter()
            .filter(|c| c.state == CallState::Active && !c.answered)
            .map(|c| &c.from)
            .collect();
        let keys: Vec<Value> = cfg
            .keys
            .slots(panel)
            .iter()
            .enumerate()
            .map(|(slot, k)| match k {
                None => Value::Null,
                Some(k) => json!({
                    "alias": k.alias,
                    "name": k.name,
                    "kind": k.kind,
                    "type": k.kind.label(),
                    "targets": k.targets,
                    "canTalk": k.can_talk,
                    "canListen": k.can_listen,
                    // Allumés quand toutes ses cibles le sont (une touche de groupe aussi).
                    "talk": k.can_talk && (rt.talk.contains(&slot)
                        || (!k.targets.is_empty() && k.targets.iter().all(|t| me.talks.contains(t)))),
                    "listen": k.can_listen && (rt.listen.contains(&slot)
                        || (!k.targets.is_empty() && k.targets.iter().all(|t| me.listens.contains(t)))),
                    "call": k.targets.iter().any(|t| calling.contains(&t)),
                }),
            })
            .collect();
        let name_of = |n: u32| cfg.settings.panel(n).map(|p| p.name.clone()).unwrap_or_default();
        let partylines: Vec<Value> = cfg
            .settings
            .partylines
            .iter()
            .map(|pl| {
                let t = Target::Pl(pl.alias.clone());
                let talkers: Vec<Value> = l
                    .iter()
                    .filter(|p| p.talks.contains(&t))
                    .map(|p| json!({ "number": p.number, "name": name_of(p.number) }))
                    .collect();
                let listeners: Vec<Value> = l
                    .iter()
                    .filter(|p| p.listens.contains(&t))
                    .map(|p| json!({ "number": p.number, "name": name_of(p.number) }))
                    .collect();
                let can = cfg.keys.may(panel, &t);
                json!({
                    "canTalk": can.0,
                    "canListen": can.1,
                    "alias": pl.alias,
                    "name": pl.name,
                    "port": pl.port,
                    "talk": me.talks.contains(&t),
                    "listen": me.listens.contains(&t),
                    "talkers": talkers,
                    "listeners": listeners,
                })
            })
            .collect();
        let calls: Vec<Value> = rt
            .calls
            .iter()
            .map(|c| {
                json!({
                    "at": c.at,
                    "alias": c.alias,
                    "state": match c.state {
                        CallState::Active => "active",
                        CallState::Answered => "answered",
                        CallState::Missed => "missed",
                    },
                    "answered": c.answered,
                })
            })
            .collect();
        // À qui il parle, qui il écoute, toutes pages confondues.
        let on: BTreeSet<&Target> = me.talks.iter().chain(&me.listens).collect();
        let active: Vec<Value> = on
            .into_iter()
            .map(|t| {
                let can = cfg.keys.may(panel, t);
                json!({
                    "canTalk": can.0,
                    "canListen": can.1,
                    "target": t,
                    "alias": caller_alias(&cfg, panel, t),
                    "talk": me.talks.contains(t),
                    "listen": me.listens.contains(t),
                })
            })
            .collect();
        let reply = rt.calls.front().map(|c| {
            json!({
                "alias": c.alias, "at": c.at, "on": rt.reply, "active": c.state == CallState::Active,
                "can": cfg.keys.may(panel, &c.from).0,
            })
        });
        let port = cfg.settings.port(def.port);
        json!({
            "panel": {
                "number": def.number,
                "name": def.name,
                "port": def.port,
                "portName": port.map(|p| p.name.clone()).unwrap_or_default(),
            },
            "matrix": { "name": cfg.settings.matrix, "link": cfg.settings.link, "state": inner.matrix.name() },
            "audio": self.fluidity.view(),
            "pages": PAGES,
            "perPage": KEYS,
            "keys": keys,
            "muted": rt.muted,
            "talking": !me.talks.is_empty() && !me.muted,
            "reply": reply,
            "active": active,
            "calls": calls,
            "partylines": partylines,
        })
    }

    /// Les niveaux d'un panel : ce qu'il entendrait de chaque touche, de chaque partyline.
    pub fn levels(&self, panel: u32) -> Value {
        let cfg = self.config();
        let l = {
            let inner = self.inner.lock().unwrap();
            lives(&cfg, &inner)
        };
        let lv = self.levels.lock().unwrap().clone();
        let get = |i: &In| lv.get(i).copied().unwrap_or(0.0);
        let of = |t: &Target| -> f32 {
            match t {
                Target::Port(n) => get(&In::Rx(*n)),
                Target::Panel(q) => get(&In::Mic(*q)),
                Target::Pl(a) => routing::pl_inputs(&cfg.settings, &l, a)
                    .iter()
                    .filter(|i| **i != In::Mic(panel))
                    .map(get)
                    .fold(0.0, f32::max),
                Target::Ifb(a) => routing::ifb_inputs(&cfg.settings, &l, a)
                    .iter()
                    .filter(|(i, _)| *i != In::Mic(panel))
                    .map(|(i, g)| get(i) * g)
                    .fold(0.0, f32::max),
            }
        };
        let keys: Vec<u8> = cfg
            .keys
            .slots(panel)
            .iter()
            .map(|k| k.map_or(0, |k| level_pct(k.targets.iter().map(of).fold(0.0, f32::max))))
            .collect();
        let pls: Vec<u8> = cfg
            .settings
            .partylines
            .iter()
            .map(|p| level_pct(of(&Target::Pl(p.alias.clone()))))
            .collect();
        json!({ "lv": keys, "pl": pls })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{PanelDef, Partyline, Port};

    fn hub() -> Hub {
        let port = |n, name: &str| Port { number: n, name: name.into(), ..Default::default() };
        let settings = Settings {
            ports: vec![port(1, "DIR"), port(107, "P07")],
            panels: vec![
                PanelDef { number: 7, name: "Réalisation".into(), port: 107, ..Default::default() },
                PanelDef { number: 8, name: "Plateau".into(), ..Default::default() },
            ],
            partylines: vec![Partyline { alias: "PL 1".into(), ..Default::default() }],
            ..Default::default()
        };
        let mut keys = Keys::default();
        let k = |alias: &str, t: Target| Some(Key { alias: alias.into(), targets: vec![t], ..Default::default() });
        keys.set(7, 0, k("DIR", Target::Port(1))).unwrap();
        keys.set(7, 1, k("PLATEAU", Target::Panel(8))).unwrap();
        keys.set(8, 0, k("REAL", Target::Panel(7))).unwrap();
        keys.set(7, 2, k("PL 1", Target::Pl("PL 1".into()))).unwrap();
        Hub::new(settings, keys)
    }

    fn key(v: &Value, slot: usize) -> (bool, bool, bool) {
        let k = &v["keys"][slot];
        (k["talk"].as_bool().unwrap(), k["listen"].as_bool().unwrap(), k["call"].as_bool().unwrap())
    }

    #[test]
    fn a_target_is_cut_without_the_rest_of_its_group() {
        let h = hub();
        let cfg = h.config();
        let mut keys = cfg.keys.clone();
        let grp = Key { alias: "TOUS".into(), kind: crate::config::Kind::Grp, targets: vec![Target::Port(1), Target::Panel(8)], ..Default::default() };
        keys.set(7, 40, Some(grp)).unwrap();
        h.set_config(cfg.settings.clone(), keys);
        h.command(7, Cmd::Talk { slot: 40, on: true }, true).unwrap();
        let alias = |v: &Value| v["active"].as_array().unwrap().iter().map(|a| a["alias"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(alias(&h.view(7)), ["DIR", "PLATEAU"]);
        h.command(7, Cmd::TargetTalk { target: Target::Port(1), on: false }, true).unwrap();
        let v = h.view(7);
        assert_eq!(alias(&v), ["PLATEAU"]);
        assert!(!v["keys"][40]["talk"].as_bool().unwrap() && key(&v, 1).0);
        assert!(h.command(7, Cmd::TargetTalk { target: Target::Port(1), on: true }, false).is_err());
    }

    #[test]
    fn a_moved_key_keeps_its_lights_and_a_replaced_one_goes_dark() {
        let h = hub();
        h.command(7, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        h.command(7, Cmd::Listen { slot: 0, on: true }, true).unwrap();
        let cfg = h.config();
        let mut keys = cfg.keys.clone();
        keys.swap(7, 0, 1).unwrap();
        h.set_config(cfg.settings.clone(), keys.clone());
        let v = h.view(7);
        assert_eq!((key(&v, 0).0, key(&v, 1).0, key(&v, 1).1), (false, true, true));
        // La même place vers quelqu'un d'autre : le micro ne le suit pas.
        keys.set(7, 1, Some(Key { alias: "X".into(), targets: vec![Target::Port(107)], ..Default::default() })).unwrap();
        h.set_config(cfg.settings.clone(), keys);
        assert!(h.view(7)["active"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_key_that_only_listens_never_opens_the_mic() {
        let h = hub();
        let cfg = h.config();
        let set = |talk: bool, listen: bool| {
            let mut keys = h.config().keys.clone();
            for t in [Target::Pl("PL 1".into()), Target::Port(1)] {
                keys.set_link(7, &t, talk, listen, "", "").unwrap();
            }
            h.set_config(cfg.settings.clone(), keys);
        };
        let pl = || Cmd::PlTalk { alias: "PL 1".into(), on: true };
        h.command(7, pl(), true).unwrap();
        h.command(7, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        h.command(7, Cmd::Listen { slot: 0, on: true }, true).unwrap();
        // Le droit retiré pendant qu'il parle : coupé, l'écoute reste.
        set(false, true);
        assert!(h.routes().of(routing::Out::Tx(1)).is_none());
        let v = h.view(7);
        assert_eq!((key(&v, 0), v["keys"][0]["canTalk"].as_bool()), ((false, true, false), Some(false)));
        for c in [pl(), Cmd::Talk { slot: 0, on: true }, Cmd::Answer { slot: 0 }, Cmd::TargetTalk { target: Target::Port(1), on: true }] {
            assert!(h.command(7, c, true).is_err());
        }
        // Rendu : le micro ne se rouvre pas tout seul.
        set(true, true);
        assert!(h.routes().of(routing::Out::Tx(1)).is_none());
        assert!(!h.view(7)["partylines"][0]["talk"].as_bool().unwrap());
        // Répondre à qui on ne peut pas parler : non.
        let mut keys = h.config().keys.clone();
        keys.set_link(7, &Target::Panel(8), false, true, "", "").unwrap();
        h.set_config(cfg.settings.clone(), keys);
        h.command(8, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        assert_eq!(h.view(7)["reply"]["can"], false);
        assert!(h.command(7, Cmd::Reply { on: true }, true).is_err());
    }

    #[test]
    fn who_opened_a_panel() {
        let h = hub();
        let (a, _ra) = h.join(7, "Ann");
        let (_b, _rb) = h.join(7, "Ann");
        assert_eq!(h.openers(7), ["Ann"]);
        assert!(h.openers(8).is_empty());
        h.leave(a.id);
        assert_eq!(h.openers(7), ["Ann"]);
    }

    #[test]
    fn talk_needs_the_right() {
        let h = hub();
        assert!(h.command(7, Cmd::Talk { slot: 0, on: true }, false).is_err());
        assert!(h.command(7, Cmd::Listen { slot: 0, on: true }, false).is_ok());
        assert!(h.command(7, Cmd::Talk { slot: 5, on: true }, true).is_err());
        assert!(h.command(99, Cmd::AllOff, true).is_err());
    }

    #[test]
    fn keys_route() {
        let h = hub();
        h.command(7, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        let r = h.routes();
        assert!(r.of(routing::Out::Tx(1)).unwrap().contains_key(&In::Mic(7)));
        assert_eq!(key(&h.view(7), 0), (true, false, false));
        h.command(7, Cmd::Mute { on: true }, true).unwrap();
        assert!(h.routes().of(routing::Out::Tx(1)).is_none());
        assert_eq!(h.view(7)["talking"], false);
    }

    #[test]
    fn a_panel_calls_another() {
        let h = hub();
        // 8 parle à 7 : 7 l'entend, sa touche PLATEAU clignote.
        h.command(8, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        assert!(h.routes().of(routing::Out::Speaker(7)).unwrap().contains_key(&In::Mic(8)));
        let v = h.view(7);
        assert_eq!(key(&v, 1), (false, false, true));
        assert_eq!(v["calls"][0]["alias"], "PLATEAU");
        assert_eq!(v["calls"][0]["state"], "active");
        assert_eq!(v["reply"]["alias"], "PLATEAU");
        // 7 répond par « Répondre » : il parle à 8, l'appel est répondu.
        h.command(7, Cmd::Reply { on: true }, true).unwrap();
        assert!(h.routes().of(routing::Out::Speaker(8)).unwrap().contains_key(&In::Mic(7)));
        assert!(!key(&h.view(7), 1).2);
        h.command(7, Cmd::Reply { on: false }, true).unwrap();
        h.command(8, Cmd::Talk { slot: 0, on: false }, true).unwrap();
        assert_eq!(h.view(7)["calls"][0]["state"], "answered");
        // Un second appel, sans réponse : manqué.
        h.command(8, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        h.command(8, Cmd::Talk { slot: 0, on: false }, true).unwrap();
        let v = h.view(7);
        assert_eq!(v["calls"][0]["state"], "missed");
        assert_eq!(v["calls"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_port_calls() {
        let h = hub();
        // Le port de DIR parle : la touche clignote, on ne l'entend pas encore.
        h.set_vox([1].into());
        let v = h.view(7);
        assert_eq!(key(&v, 0), (false, false, true));
        assert!(!h.routes().of(routing::Out::Speaker(7)).unwrap().contains_key(&In::Rx(1)));
        // Répondre : parler et écouter.
        h.command(7, Cmd::Answer { slot: 0 }, true).unwrap();
        assert_eq!(key(&h.view(7), 0), (true, true, false));
        assert!(h.routes().of(routing::Out::Speaker(7)).unwrap().contains_key(&In::Rx(1)));
        h.set_vox(BTreeSet::new());
        assert_eq!(h.view(7)["calls"][0]["state"], "answered");
        // Son port à lui appelle, même entendu.
        h.set_vox([107].into());
        assert_eq!(h.view(7)["calls"][0]["alias"], "P07");
        // Le panel 8 n'a pas de touche vers le port 1 : pas d'appel.
        h.set_vox([1].into());
        assert!(h.view(8)["calls"].as_array().unwrap().is_empty());
    }

    #[test]
    fn last_client_closes_the_mic() {
        let h = hub();
        let (a, _ra) = h.join(7, "");
        let (b, _rb) = h.join(7, "");
        h.command(7, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        h.command(7, Cmd::Listen { slot: 0, on: true }, true).unwrap();
        h.leave(a.id);
        assert_eq!(key(&h.view(7), 0), (true, true, false));
        h.leave(b.id);
        assert_eq!(key(&h.view(7), 0), (false, true, false));
        h.command(7, Cmd::AllOff, true).unwrap();
        assert_eq!(key(&h.view(7), 0), (false, false, false));
    }

    #[test]
    fn partyline_tab() {
        let h = hub();
        h.command(7, Cmd::PlTalk { alias: "PL 1".into(), on: true }, true).unwrap();
        h.command(8, Cmd::PlListen { alias: "PL 1".into(), on: true }, true).unwrap();
        let v = h.view(8);
        assert_eq!(v["partylines"][0]["talkers"][0]["number"], 7);
        assert_eq!(v["partylines"][0]["listen"], true);
        // La touche PL 1 du panel 7 s'allume aussi.
        assert!(key(&h.view(7), 2).0);
        assert!(h.routes().of(routing::Out::Speaker(8)).unwrap().contains_key(&In::Mic(7)));
        h.command(7, Cmd::Talk { slot: 2, on: true }, true).unwrap();
        h.command(7, Cmd::PlTalk { alias: "PL 1".into(), on: false }, true).unwrap();
        assert!(!key(&h.view(7), 2).0);
        assert!(h.command(7, Cmd::PlTalk { alias: "PL 9".into(), on: true }, true).is_err());
    }

    #[test]
    fn keys_removed_stop() {
        let h = hub();
        h.command(7, Cmd::Talk { slot: 0, on: true }, true).unwrap();
        let mut keys = h.config().keys.clone();
        keys.set(7, 0, None).unwrap();
        h.set_config(h.config().settings.clone(), keys);
        assert!(h.routes().of(routing::Out::Tx(1)).is_none());
        assert!(h.view(7)["keys"][0].is_null());
        assert_eq!(h.view(99)["gone"], true);
    }

    #[test]
    fn levels_of_keys() {
        let h = hub();
        let mut l = HashMap::new();
        l.insert(In::Rx(1), 1.0);
        l.insert(In::Mic(8), 0.001);
        h.set_levels(l, HashMap::new());
        let v = h.levels(7);
        assert_eq!(v["lv"][0], 100);
        assert_eq!(v["lv"][1], 0);
        assert_eq!(v["lv"][3], 0);
        assert_eq!(v["lv"].as_array().unwrap().len(), PAGES * KEYS);
    }
}
