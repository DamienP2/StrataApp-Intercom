//! Le son : 48 kHz, mono, par blocs de 10 ms. Le tampon de gigue du micro de chaque navigateur,
//! le mélange d'une sortie, les niveaux, le seuil d'un appel venu d'un port, et le PCM 16 bits
//! échangé avec le navigateur.
use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::routing::In;

/// Échantillons par seconde.
pub const RATE: usize = 48_000;
/// Un bloc : 10 ms.
pub const FRAME: usize = RATE / 100;

/// Le tampon de gigue d'un micro reçu du navigateur : les blocs n'arrivent pas à intervalles
/// réguliers (réseau, Wi-Fi, téléphone), et l'horloge du navigateur n'est pas celle du serveur.
///
/// - Il se remplit jusqu'à la cible avant de rendre du son (amorçage).
/// - Vide en cours de route : du silence, il se réamorce, et la cible monte de 10 ms (120 ms au
///   plus).
/// - Trop plein (cible + 60 ms) : le plus ancien est jeté, on revient à la cible (une horloge du
///   navigateur un peu rapide, une rafale après un trou).
/// - Dix secondes sans manque : la cible redescend de 10 ms (20 ms au moins).
#[derive(Debug)]
pub struct Jitter {
    buf: VecDeque<f32>,
    target: usize,
    priming: bool,
    /// Blocs rendus depuis le dernier manque.
    calm: usize,
    /// Manques depuis le départ (pour le journal).
    pub underruns: u64,
}

const MIN_TARGET: usize = 2 * FRAME;
const MAX_TARGET: usize = 12 * FRAME;
const OVER: usize = 6 * FRAME;

impl Default for Jitter {
    fn default() -> Self {
        Jitter { buf: VecDeque::new(), target: 4 * FRAME, priming: true, calm: 0, underruns: 0 }
    }
}

impl Jitter {
    pub fn push(&mut self, pcm: &[f32]) {
        self.buf.extend(pcm.iter().copied());
        let max = self.target + OVER;
        if self.buf.len() > max {
            let extra = self.buf.len() - self.target;
            self.buf.drain(..extra);
        }
    }

    /// Ce qui est en attente, en échantillons.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn target(&self) -> usize {
        self.target
    }

    /// Un bloc dans `out` ; faux : rien à rendre (amorçage), `out` reste du silence.
    pub fn pop(&mut self, out: &mut [f32]) -> bool {
        out.fill(0.0);
        if self.priming {
            if self.buf.len() < self.target {
                return false;
            }
            self.priming = false;
        }
        let n = out.len().min(self.buf.len());
        for (o, s) in out.iter_mut().zip(self.buf.drain(..n)) {
            *o = s;
        }
        if n < out.len() {
            // Un manque : la suite attend d'avoir de nouveau la cible, plus haute.
            self.underruns += 1;
            self.priming = true;
            self.calm = 0;
            self.target = (self.target + FRAME).min(MAX_TARGET);
            return n > 0;
        }
        self.calm += 1;
        if self.calm >= 1000 && self.target > MIN_TARGET {
            self.calm = 0;
            self.target -= FRAME;
        }
        true
    }
}

/// Ajoute `src × gain` à `dst`.
pub fn add(dst: &mut [f32], src: &[f32], gain: f32) {
    if gain == 1.0 {
        for (d, s) in dst.iter_mut().zip(src) {
            *d += *s;
        }
    } else {
        for (d, s) in dst.iter_mut().zip(src) {
            *d += *s * gain;
        }
    }
}

/// Une saturation douce au-delà de 0,9 : des voix qui s'additionnent ne craquent pas.
pub fn limit(x: f32) -> f32 {
    const K: f32 = 0.9;
    let a = x.abs();
    if a <= K {
        x
    } else {
        let y = K + (1.0 - K) * ((a - K) / (1.0 - K)).tanh();
        y.copysign(x)
    }
}

/// Le mélange d'une sortie : ses entrées (celles qui manquent sont du silence), avec leur gain.
/// Faux : aucune entrée n'avait de son.
pub fn mix(ins: &BTreeMap<In, f32>, bufs: &HashMap<In, Vec<f32>>, out: &mut [f32]) -> bool {
    out.fill(0.0);
    let mut any = false;
    for (i, g) in ins {
        if let Some(b) = bufs.get(i) {
            add(out, b, *g);
            any = true;
        }
    }
    if any {
        for x in out.iter_mut() {
            *x = limit(*x);
        }
    }
    any
}

/// La crête d'un bloc (linéaire, 0 à 1).
pub fn peak(b: &[f32]) -> f32 {
    b.iter().fold(0f32, |m, x| m.max(x.abs())).min(1.0)
}

/// Linéaire → dBFS.
pub fn db(x: f32) -> f32 {
    if x <= 1e-6 {
        -120.0
    } else {
        20.0 * x.log10()
    }
}

/// Le seuil d'un appel venu d'un port : actif dès que le son passe le seuil, tenu 1,5 s après.
#[derive(Debug, Default)]
pub struct Vox {
    hold: usize,
}

impl Vox {
    /// Un bloc de plus, à ce niveau (linéaire) ; vrai tant que le port appelle.
    pub fn feed(&mut self, level: f32, threshold_db: f32) -> bool {
        if db(level) >= threshold_db {
            self.hold = 150;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        self.hold > 0
    }

    pub fn active(&self) -> bool {
        self.hold > 0
    }
}

/// PCM 16 bits signé, petit-boutiste → flottants.
pub fn from_pcm16(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect()
}

/// Flottants → PCM 16 bits signé, petit-boutiste, derrière `head`.
pub fn to_pcm16(head: u8, s: &[f32]) -> Vec<u8> {
    let mut v = Vec::with_capacity(1 + s.len() * 2);
    v.push(head);
    for x in s {
        let i = (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        v.extend_from_slice(&i.to_le_bytes());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(v: f32) -> Vec<f32> {
        vec![v; FRAME]
    }

    #[test]
    fn jitter_primes_then_plays() {
        let mut j = Jitter::default();
        let mut out = frame(9.0);
        // Pas assez : rien, du silence.
        j.push(&frame(0.1));
        assert!(!j.pop(&mut out));
        assert!(out.iter().all(|x| *x == 0.0));
        for _ in 0..3 {
            j.push(&frame(0.1));
        }
        assert!(j.pop(&mut out));
        assert!(out.iter().all(|x| (*x - 0.1).abs() < 1e-6));
        assert_eq!(j.len(), 3 * FRAME);
    }

    #[test]
    fn jitter_underrun_raises_the_target() {
        let mut j = Jitter::default();
        let t0 = j.target();
        for _ in 0..4 {
            j.push(&frame(0.2));
        }
        let mut out = frame(0.0);
        for _ in 0..4 {
            assert!(j.pop(&mut out));
        }
        // Vide : un manque, la cible monte, il se réamorce.
        assert!(!j.pop(&mut out));
        assert_eq!(j.underruns, 1);
        assert_eq!(j.target(), t0 + FRAME);
        for _ in 0..4 {
            j.push(&frame(0.2));
        }
        assert!(!j.pop(&mut out));
        j.push(&frame(0.2));
        assert!(j.pop(&mut out));
    }

    #[test]
    fn jitter_drops_when_too_full() {
        let mut j = Jitter::default();
        // Une rafale de 300 ms : il garde la cible, le plus récent.
        for i in 0..30 {
            j.push(&frame(i as f32 / 100.0));
        }
        assert!(j.len() <= j.target() + OVER);
        let mut out = frame(0.0);
        assert!(j.pop(&mut out));
        assert!(out[0] > 0.2);
    }

    #[test]
    fn jitter_follows_a_steady_stream() {
        // Un navigateur un peu en avance sur le serveur (un bloc de plus tous les 100) : le
        // tampon ne grossit pas sans fin, et le son ne manque jamais après l'amorçage.
        let mut j = Jitter::default();
        let mut out = frame(0.0);
        let mut silent = 0;
        for k in 0..5000 {
            j.push(&frame(0.3));
            if k % 100 == 0 {
                j.push(&frame(0.3));
            }
            if !j.pop(&mut out) {
                silent += 1;
            }
            assert!(j.len() <= j.target() + OVER);
        }
        assert!(silent <= 4);
        assert_eq!(j.underruns, 0);
    }

    #[test]
    fn jitter_target_goes_back_down() {
        let mut j = Jitter::default();
        let mut out = frame(0.0);
        // Deux manques.
        for _ in 0..2 {
            while j.pop(&mut out) {}
            for _ in 0..12 {
                j.push(&frame(0.1));
            }
        }
        let high = j.target();
        assert!(high > 4 * FRAME);
        for _ in 0..3000 {
            j.push(&frame(0.1));
            j.pop(&mut out);
        }
        assert!(j.target() < high);
    }

    #[test]
    fn mixing() {
        let mut bufs = HashMap::new();
        bufs.insert(In::Mic(1), frame(0.25));
        bufs.insert(In::Rx(2), frame(0.5));
        let mut ins = BTreeMap::new();
        ins.insert(In::Mic(1), 1.0);
        ins.insert(In::Rx(2), 0.5);
        ins.insert(In::Mic(9), 1.0);
        let mut out = frame(0.0);
        assert!(mix(&ins, &bufs, &mut out));
        assert!(out.iter().all(|x| (*x - 0.5).abs() < 1e-6));
        // Rien de ce qu'il faut : silence.
        let mut only = BTreeMap::new();
        only.insert(In::Mic(9), 1.0);
        assert!(!mix(&only, &bufs, &mut out));
        assert!(out.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn limiter_is_soft_and_bounded() {
        assert_eq!(limit(0.5), 0.5);
        assert_eq!(limit(-0.9), -0.9);
        let a = limit(1.5);
        assert!(a > 0.9 && a < 1.0);
        assert!(limit(10.0) <= 1.0);
        assert_eq!(limit(-1.5), -a);
        assert!(limit(1.2) < limit(1.5));
    }

    #[test]
    fn vox_holds() {
        let mut v = Vox::default();
        assert!(!v.feed(0.0, -40.0));
        assert!(v.feed(0.1, -40.0));
        for _ in 0..149 {
            assert!(v.feed(0.0, -40.0));
        }
        assert!(!v.feed(0.0, -40.0));
        assert!(!v.feed(0.005, -40.0));
    }

    #[test]
    fn pcm16_round_trip() {
        let s = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0];
        let b = to_pcm16(2, &s);
        assert_eq!(b[0], 2);
        let back = from_pcm16(&b[1..]);
        assert_eq!(back.len(), s.len());
        for (a, b) in s.iter().zip(&back) {
            assert!((a.clamp(-1.0, 1.0) - b).abs() < 1e-3);
        }
        assert!(peak(&back) > 0.999);
        assert!(db(0.1) > -20.1 && db(0.1) < -19.9);
    }
}
