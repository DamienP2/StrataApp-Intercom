//! Le moteur du son : un bloc de 10 ms à la fois, il lit ce que la ODIN envoie (les flux
//! ST 2110-30 reçus par le Core, en MXL) et les programmes des IFB, prend le micro de chaque
//! navigateur (son tampon de gigue), mélange chaque sortie d'après le routage, envoie à chaque
//! navigateur son haut-parleur et écrit vers la ODIN les flux envoyés par le Core.
//!
//! Un flux ST 2110-30 porte plusieurs canaux : chaque port de la ODIN en prend un, à la réception
//! comme à l'envoi. Un flux envoyé est écrit en entier, du silence sur les canaux sans port.
//! Sans MXL (développement), les ports se taisent ; les panels se parlent quand même.
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};
use strata_mxl::{AudioReader, AudioWriter, Mxl, Uuid};

use crate::{
    hub::Matrix,
    mix::{self, Vox, FRAME},
    routing::{In, Out},
    App,
};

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

/// Un flux lu : un bloc à chaque tour, à la suite, un peu derrière ce qui est écrit.
struct FlowIn {
    id: Uuid,
    reader: Option<AudioReader>,
    next: Option<u64>,
    buf: Vec<f32>,
    /// Le bloc de ce tour (entrelacé), s'il y en a un.
    got: bool,
}

impl FlowIn {
    fn new(id: Uuid) -> FlowIn {
        FlowIn { id, reader: None, next: None, buf: Vec::new(), got: false }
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
        let ideal = written.saturating_sub(MARGIN + FRAME as u64);
        let start = match self.next {
            Some(s) if s.abs_diff(ideal) < 4_800 => s,
            _ => ideal,
        };
        if r.read_at(start, FRAME, &mut self.buf) {
            self.next = Some(start + FRAME as u64);
            self.got = true;
        } else {
            self.next = Some(start);
        }
    }

    fn channels(&self) -> usize {
        self.reader.as_ref().map_or(1, |r| r.channels.max(1))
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
    fn sync(&mut self, app: &App, mxl: Option<&Mxl>) {
        let cfg = app.hub.config();
        let s = &cfg.settings;
        let Some(mxl) = mxl else {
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
        let flows = app.core.audio_flows();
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

/// Tourne tant qu'Intercom tourne.
pub fn run(app: Arc<App>) {
    let hub = &app.hub;
    let mut flows = Flows::default();
    let mut vox: HashMap<u32, Vox> = HashMap::new();
    let mut peaks: HashMap<In, f32> = HashMap::new();
    let mut out = vec![0f32; FRAME];
    let mut next = Instant::now();
    let mut tick: u64 = 0;
    loop {
        next += Duration::from_millis(10);
        let now = Instant::now();
        if now > next + Duration::from_millis(50) {
            // Très en retard (machine chargée, mise en veille) : on repart de maintenant.
            next = now;
        } else if next > now {
            std::thread::sleep(next - now);
        }
        tick += 1;
        if tick % 100 == 1 {
            let mxl = app.mxl();
            flows.sync(&app, mxl.as_deref());
            hub.set_matrix(flows.matrix(&app));
        }
        let cfg = hub.config();
        let s = &cfg.settings;
        let routes = hub.routes();
        let mut bufs: HashMap<In, Vec<f32>> = HashMap::new();
        // Ce que la ODIN envoie, les programmes.
        for f in flows.ins.values_mut() {
            f.read();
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
            hub.set_levels(std::mem::take(&mut peaks));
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
            let c = p.tx_ch as usize - 1;
            if c < o.channels {
                for (k, x) in out.iter().enumerate() {
                    o.buf[k * o.channels + c] = *x;
                }
            }
        }
        for (n, o) in flows.outs.iter_mut() {
            if let Err(e) = o.writer.write_interleaved(&o.buf) {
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
}
