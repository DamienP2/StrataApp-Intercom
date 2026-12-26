//! Le moteur du son : un bloc de 10 ms à la fois, il lit ce que la ODIN envoie (les flux
//! ST 2110-30 reçus par le Core, en MXL) et les programmes des IFB, prend le micro de chaque
//! navigateur (son tampon de gigue), mélange chaque sortie d'après le routage, envoie à chaque
//! navigateur son haut-parleur et écrit vers la ODIN les flux envoyés par le Core.
//!
//! Un flux ST 2110-30 porte plusieurs canaux : chaque port de la ODIN en prend un, à la réception
//! comme à l'envoi. Un flux envoyé est écrit en entier, du silence sur les canaux sans port.
//! Sans MXL (développement), les ports se taisent ; les panels se parlent quand même.
//!
//! - Chaque bloc écrit vers la ODIN est posé à son instant sur l'heure de MXL, à la suite du
//!   précédent (`pace::AudioPace`, `write_at`) : un retard du fil est rattrapé d'un coup, un trou
//!   est écrit en silence. Jamais « écrire à la suite » sans regarder l'heure.
//! - Le fil du son tourne en temps réel quand le Core le permet (`rt`) et n'interroge jamais le
//!   Core : un autre fil (`intercom-plan`) lit pour lui les flux et ouvre MXL.
use std::{
    collections::{BTreeSet, HashMap},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use strata_mxl::{AudioReader, AudioWriter, Mxl, Uuid};

use crate::{
    hub::Matrix,
    mix::{self, Vox, FRAME},
    pace::{AudioPace, Turn, RATE},
    routing::{In, Out},
    rt, App,
};

/// Les compteurs du son, cumulés depuis le lancement (dans l'état des panels, `audio`).
#[derive(Default)]
pub struct Fluidity {
    /// Blocs écrits vers la ODIN en retard sur leur instant (rattrapés).
    pub late: AtomicU64,
    /// Fois où l'écriture est repartie de maintenant (un silence vers la ODIN).
    pub holes: AtomicU64,
    /// Blocs manqués à la lecture d'un flux reçu (un silence de 10 ms dans un port).
    pub underruns: AtomicU64,
    /// Le fil du son tourne en temps réel.
    pub realtime: AtomicBool,
}

impl Fluidity {
    pub fn view(&self) -> serde_json::Value {
        serde_json::json!({
            "late": self.late.load(Ordering::Relaxed),
            "holes": self.holes.load(Ordering::Relaxed),
            "underruns": self.underruns.load(Ordering::Relaxed),
            "realtime": self.realtime.load(Ordering::Relaxed),
        })
    }
}

/// Combien on lit derrière ce que le Core a écrit : la gigue de la réception (20 ms).
const MARGIN: u64 = 960;

/// L'identifiant MXL d'un flux : `uuid:<id>`, sinon d'après son nom (`2110/<flux>`).
pub fn flow_uuid(name: &str) -> Option<Uuid> {
    match name.strip_prefix("uuid:") {
        Some(u) => Uuid::parse_str(u).ok(),
        None if !name.is_empty() => Some(strata_mxl::flow_id(name)),
        None => None,
    }
}

/// Un canal (0…) d'un bloc entrelacé ; du silence s'il n'y est pas.
pub fn channel(frame: &[f32], chans: usize, c: usize) -> Vec<f32> {
    let n = frame.len() / chans.max(1);
    if c >= chans {
        return vec![0.0; n];
    }
    (0..n).map(|k| frame[k * chans + c]).collect()
}

/// La marge qu'un flux lu doit garder en trop, au pire moment des cinq dernières secondes, pour
/// que la lecture se rapproche d'un bloc de ce qui est écrit.
const SPARE: u64 = MARGIN + FRAME as u64;
/// Tous les combien de blocs on regarde s'il faut se rapprocher (5 s).
const SETTLE: u32 = 500;

/// Un flux lu : un bloc à chaque tour, à la suite, un peu derrière ce qui est écrit.
///
/// Un bloc pas encore écrit (la gigue de l'écrivain, un à-coup) : du silence ce tour-ci, et la
/// lecture garde ce recul de plus. Elle le rend ensuite, un bloc à la fois en fondu enchaîné,
/// quand le flux a de nouveau eu de l'avance pendant cinq secondes : la latence ne reste pas
/// montée.
struct FlowIn {
    id: Uuid,
    reader: Option<AudioReader>,
    next: Option<u64>,
    buf: Vec<f32>,
    /// Le bloc d'après, pour le fondu.
    ahead: Vec<f32>,
    /// Le bloc de ce tour (entrelacé), s'il y en a un.
    got: bool,
    /// La plus petite avance du flux sur la lecture depuis `since` blocs.
    spare: u64,
    since: u32,
    /// Blocs manqués alors que le flux arrive.
    missed: u64,
}

/// Où lire quand `written` est le dernier échantillon écrit : à la suite (`next`) tant que la
/// lecture reste à moins de 100 ms de sa place (20 ms derrière l'écrivain), sinon à sa place.
fn read_from(next: Option<u64>, written: u64) -> u64 {
    let ideal = written.saturating_sub(MARGIN + FRAME as u64);
    match next {
        Some(s) if s.abs_diff(ideal) < 4_800 => s,
        _ => ideal,
    }
}

impl FlowIn {
    fn new(id: Uuid) -> FlowIn {
        FlowIn { id, reader: None, next: None, buf: Vec::new(), ahead: Vec::new(), got: false, spare: u64::MAX, since: 0, missed: 0 }
    }

    /// Ouvert quand le Core l'écrit, rouvert quand il l'a recréé, fermé quand il a disparu.
    fn check(&mut self, mxl: &Mxl) {
        if !mxl.is_active(self.id) {
            self.reader = None;
            return;
        }
        if self.reader.as_ref().is_none_or(|r| mxl.stale(self.id, r.stamp)) {
            self.reader = None;
            self.next = None;
            match mxl.audio_reader(self.id) {
                Ok(r) => self.reader = Some(r),
                Err(e) => tracing::debug!("{e}"),
            }
        }
    }

    /// Le flux arrive-t-il (écrit il y a moins d'une demi-seconde) ?
    fn alive(&self) -> bool {
        self.reader
            .as_ref()
            .is_some_and(|r| r.written().is_some_and(|w| r.now().abs_diff(w) < 24_000))
    }

    fn read(&mut self) {
        self.got = false;
        let Some(r) = &self.reader else { return };
        let Some(written) = r.written() else { return };
        let start = read_from(self.next, written);
        if !r.read_at(start, FRAME, &mut self.buf) {
            // Pas encore écrit : ce bloc attend le tour suivant. Compté si le flux arrive.
            if self.next.is_some() && r.now().abs_diff(written) < 24_000 {
                self.missed += 1;
            }
            self.next = Some(start);
            (self.spare, self.since) = (u64::MAX, 0);
            return;
        }
        self.got = true;
        let mut end = start + FRAME as u64;
        self.spare = self.spare.min((written + 1).saturating_sub(end));
        self.since += 1;
        if self.since >= SETTLE {
            // Cinq secondes avec au moins un bloc de trop : on le rend, en fondu enchaîné.
            if self.spare != u64::MAX && self.spare >= SPARE && r.read_at(end, FRAME, &mut self.ahead) {
                let ch = r.channels.max(1);
                crossfade(&mut self.buf, &self.ahead, ch);
                end += FRAME as u64;
            }
            (self.spare, self.since) = (u64::MAX, 0);
        }
        self.next = Some(end);
    }

    fn channels(&self) -> usize {
        self.reader.as_ref().map_or(1, |r| r.channels.max(1))
    }
}

/// `a` (entrelacé, `ch` canaux) fondu vers `b` sur toute sa longueur.
fn crossfade(a: &mut [f32], b: &[f32], ch: usize) {
    let n = (a.len() / ch.max(1)).max(1);
    for (k, (x, y)) in a.iter_mut().zip(b).enumerate() {
        let w = (k / ch.max(1)) as f32 / n as f32;
        *x = *x * (1.0 - w) + *y * w;
    }
}

/// Un flux écrit vers la ODIN.
struct FlowOut {
    writer: AudioWriter,
    channels: usize,
    buf: Vec<f32>,
}

/// Les flux à lire et à écrire d'après les réglages.
#[derive(Default)]
struct Flows {
    ins: HashMap<String, FlowIn>,
    outs: HashMap<String, FlowOut>,
    /// Les flux qu'on n'a pas pu écrire (dit une fois).
    failed: BTreeSet<String>,
}

impl Flows {
    fn sync(&mut self, app: &App, p: &Planned) {
        let cfg = app.hub.config();
        let s = &cfg.settings;
        let Some(mxl) = p.mxl.as_deref() else {
            self.ins.clear();
            self.outs.clear();
            return;
        };
        // Lus : ce que la ODIN envoie, les programmes des IFB.
        let want: BTreeSet<String> = s
            .ports
            .iter()
            .map(|p| p.rx.clone())
            .chain(s.ifbs.iter().map(|i| i.program.clone()))
            .filter(|n| !n.is_empty())
            .collect();
        self.ins.retain(|n, _| want.contains(n));
        for n in &want {
            let Some(id) = flow_uuid(n) else { continue };
            self.ins.entry(n.clone()).or_insert_with(|| FlowIn::new(id)).check(mxl);
        }
        // Écrits : vers la ODIN, autant de canaux que le flux du Core en a.
        let flows = &p.flows;
        let mut want: HashMap<String, usize> = HashMap::new();
        for p in s.ports.iter().filter(|p| !p.tx.is_empty()) {
            let ch = flows
                .iter()
                .find(|f| f.name == p.tx)
                .map(|f| f.channels as usize)
                .unwrap_or(0)
                .max(p.tx_ch as usize);
            let e = want.entry(p.tx.clone()).or_insert(0);
            *e = (*e).max(ch);
        }
        self.outs.retain(|n, o| want.get(n) == Some(&o.channels));
        for (n, ch) in want {
            if self.outs.contains_key(&n) {
                continue;
            }
            let Some(id) = flow_uuid(&n) else { continue };
            match mxl.audio_writer(id, &format!("Intercom · {n}"), ch as u32) {
                Ok(writer) => {
                    tracing::info!("writing {n} ({ch} channels) to the matrix");
                    self.failed.remove(&n);
                    self.outs.insert(n, FlowOut { writer, channels: ch, buf: vec![0.0; FRAME * ch] });
                }
                Err(e) => {
                    if self.failed.insert(n.clone()) {
                        tracing::warn!("WARN cannot write {n}: {e}");
                    }
                }
            }
        }
    }

    /// L'état de la matrice : ses ports reçus.
    fn matrix(&self, app: &App) -> Matrix {
        let cfg = app.hub.config();
        let rx: BTreeSet<&String> = cfg.settings.ports.iter().map(|p| &p.rx).filter(|n| !n.is_empty()).collect();
        if rx.is_empty() {
            return Matrix::Off;
        }
        let ok = rx.iter().filter(|n| self.ins.get(**n).is_some_and(FlowIn::alive)).count();
        match ok {
            0 => Matrix::Down,
            n if n == rx.len() => Matrix::Ok,
            _ => Matrix::Partial,
        }
    }
}

/// Ce que le son lit dans le Core, revu chaque seconde par un autre fil que le sien (une requête
/// au Core peut attendre plusieurs secondes : jamais dans le fil du son).
#[derive(Default)]
struct Planned {
    mxl: Option<Arc<Mxl>>,
    flows: Vec<crate::core::AudioFlow>,
}

fn planner(app: Arc<App>, out: Arc<Mutex<Arc<Planned>>>) {
    loop {
        let p = Planned { mxl: app.mxl(), flows: app.core.audio_flows() };
        *out.lock().unwrap() = Arc::new(p);
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// L'échantillon de l'instant `ns`.
fn sample_at(ns: u64) -> u64 {
    (ns as u128 * RATE as u128 / 1_000_000_000) as u64
}

/// Tourne tant qu'Intercom tourne : un bloc de 10 ms à la fois, à son instant sur l'heure de MXL
/// (sans MXL : l'horloge monotone).
pub fn run(app: Arc<App>) {
    let hub = &app.hub;
    let planned: Arc<Mutex<Arc<Planned>>> = Arc::default();
    {
        let (a, p) = (app.clone(), planned.clone());
        std::thread::Builder::new().name("intercom-plan".into()).spawn(move || planner(a, p)).expect("plan thread");
    }
    let stats = &hub.fluidity;
    stats.realtime.store(rt::realtime("Intercom audio"), Ordering::Relaxed);
    let mut flows = Flows::default();
    let mut plan: Arc<Planned> = Arc::default();
    let mut pace = AudioPace::new(FRAME as u64, 0);
    let started = rt::mono_ns();
    let mut on_mxl = false;
    let mut vox: HashMap<u32, Vox> = HashMap::new();
    let mut peaks: HashMap<In, f32> = HashMap::new();
    let mut sent: HashMap<u32, f32> = HashMap::new();
    let mut out = vec![0f32; FRAME];
    let mut tick: u64 = 0;
    loop {
        if plan.mxl.is_some() != on_mxl {
            on_mxl = plan.mxl.is_some();
            pace.reset();
        }
        let now = match &plan.mxl {
            Some(m) => sample_at(m.now_ns()),
            None => sample_at(rt::mono_ns() - started),
        };
        // Un retard du fil se rattrape d'un coup (les blocs manqués à la suite) ; au-delà de
        // 200 ms on repart de maintenant, le trou écrit en silence.
        let (start, gap) = match pace.turn(now) {
            Turn::Wait(d) => {
                rt::sleep(d);
                continue;
            }
            Turn::Write { start, silence } => (start, silence),
        };
        tick += 1;
        if tick % 100 == 1 {
            let p = planned.lock().unwrap().clone();
            if !Arc::ptr_eq(&p, &plan) {
                plan = p;
                flows.sync(&app, &plan);
                hub.set_matrix(flows.matrix(&app));
            }
        }
        stats.late.store(pace.late(), Ordering::Relaxed);
        stats.holes.store(pace.holes(), Ordering::Relaxed);
        let cfg = hub.config();
        let s = &cfg.settings;
        let routes = hub.routes();
        let mut bufs: HashMap<In, Vec<f32>> = HashMap::new();
        // Ce que la ODIN envoie, les programmes.
        let mut missed = 0;
        for f in flows.ins.values_mut() {
            f.read();
            missed += std::mem::take(&mut f.missed);
        }
        if missed > 0 {
            stats.underruns.fetch_add(missed, Ordering::Relaxed);
        }
        for p in &s.ports {
            if let Some(f) = flows.ins.get(&p.rx).filter(|f| f.got) {
                bufs.insert(In::Rx(p.number), channel(&f.buf, f.channels(), p.rx_ch as usize - 1));
            }
        }
        for (i, b) in s.ifbs.iter().enumerate() {
            if let Some(f) = flows.ins.get(&b.program).filter(|f| f.got) {
                bufs.insert(In::Program(i), channel(&f.buf, f.channels(), b.program_ch as usize - 1));
            }
        }
        // Les micros (plusieurs navigateurs sur un panel : additionnés).
        let clients = hub.clients();
        for c in &clients {
            if c.mic.lock().unwrap().pop(&mut out) {
                let b = bufs.entry(In::Mic(c.panel)).or_insert_with(|| vec![0.0; FRAME]);
                mix::add(b, &out, 1.0);
            }
        }
        // Les niveaux, les ports qui appellent.
        for (i, b) in &bufs {
            let e = peaks.entry(*i).or_insert(0.0);
            *e = e.max(mix::peak(b));
        }
        for p in &s.ports {
            let lv = bufs.get(&In::Rx(p.number)).map_or(0.0, |b| mix::peak(b));
            vox.entry(p.number).or_default().feed(lv, s.vox);
        }
        if tick.is_multiple_of(10) {
            hub.set_levels(std::mem::take(&mut peaks), std::mem::take(&mut sent));
            vox.retain(|n, _| s.port(*n).is_some());
            let calling: BTreeSet<u32> = vox.iter().filter(|(_, v)| v.active()).map(|(n, _)| *n).collect();
            hub.set_vox(calling);
        }
        // Le haut-parleur de chaque panel ouvert.
        let mut done: BTreeSet<u32> = BTreeSet::new();
        for c in &clients {
            if !done.insert(c.panel) {
                continue;
            }
            let Some(ins) = routes.of(Out::Speaker(c.panel)) else { continue };
            if !mix::mix(ins, &bufs, &mut out) {
                continue;
            }
            let pcm = mix::to_pcm16(2, &out);
            for d in clients.iter().filter(|d| d.panel == c.panel) {
                // Un navigateur en retard perd ce bloc (son tampon le rattrapera).
                let _ = d.out.try_send(pcm.clone());
            }
        }
        // Vers la ODIN.
        for o in flows.outs.values_mut() {
            o.buf.fill(0.0);
        }
        for p in s.ports.iter().filter(|p| !p.tx.is_empty()) {
            let Some(o) = flows.outs.get_mut(&p.tx) else { continue };
            let Some(ins) = routes.of(Out::Tx(p.number)) else { continue };
            if !mix::mix(ins, &bufs, &mut out) {
                continue;
            }
            let e = sent.entry(p.number).or_insert(0.0);
            *e = e.max(mix::peak(&out));
            let c = p.tx_ch as usize - 1;
            if c < o.channels {
                for (k, x) in out.iter().enumerate() {
                    o.buf[k * o.channels + c] = *x;
                }
            }
        }
        for (n, o) in flows.outs.iter_mut() {
            let filled = match gap {
                0 => Ok(()),
                g => o.writer.write_at(start - g, &vec![0f32; g as usize * o.channels]),
            };
            if let Err(e) = filled.and_then(|_| o.writer.write_at(start, &o.buf)) {
                if tick.is_multiple_of(500) {
                    tracing::warn!("WARN {n}: {e}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_of_a_flow() {
        let frame: Vec<f32> = (0..12).map(|x| x as f32).collect();
        assert_eq!(channel(&frame, 4, 1), vec![1.0, 5.0, 9.0]);
        assert_eq!(channel(&frame, 4, 7), vec![0.0; 3]);
        assert_eq!(channel(&frame, 1, 0).len(), 12);
        assert_eq!(flow_uuid("2110/odin-rx"), Some(strata_mxl::flow_id("2110/odin-rx")));
        let u = "6f1c3c38-7f5e-4b8a-9d0e-1a2b3c4d5e6f";
        assert_eq!(flow_uuid(&format!("uuid:{u}")).unwrap().to_string(), u);
        assert_eq!(flow_uuid(""), None);
    }

    #[test]
    fn a_read_keeps_its_place_and_gives_back_its_extra_delay_with_a_crossfade() {
        // À sa place : 20 ms derrière ce qui est écrit ; à la suite tant qu'elle n'en est pas à
        // plus de 100 ms.
        assert_eq!(read_from(None, 100_000), 100_000 - 1_440);
        assert_eq!(read_from(Some(98_000), 100_000), 98_000);
        assert_eq!(read_from(Some(99_900), 100_000), 99_900);
        assert_eq!(read_from(Some(90_000), 100_000), 98_560);
        assert_eq!(read_from(Some(110_000), 100_000), 98_560);
        // Le fondu : commence sur le premier bloc, finit sur le second, canal par canal.
        let mut a = vec![1.0f32; 2 * FRAME];
        let b = vec![0.0f32; 2 * FRAME];
        crossfade(&mut a, &b, 2);
        assert_eq!((a[0], a[1]), (1.0, 1.0));
        assert!((a[FRAME] - 0.5).abs() < 0.01 && a[2 * FRAME - 1] < 0.01);
        assert!(a.windows(2).all(|w| w[1] <= w[0]));
    }
}
