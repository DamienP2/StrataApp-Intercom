//! Le mini-routage d'Intercom : d'après ce que chaque panel dit (ses touches parler) et écoute
//! (ses touches écouter), qui entend quoi. Les entrées sont les micros des panels, ce que la
//! ODIN envoie sur chaque port et le programme de chaque IFB ; les sorties, le haut-parleur de
//! chaque panel et ce qui part vers la ODIN sur chaque port.
//!
//! - Parler à un port : le micro part sur ce port ; l'écouter : on entend ce qui en vient.
//! - Parler à un panel : il l'entend tout de suite (un appel) ; l'écouter : on entend son micro.
//! - Partyline : ceux qui y parlent (et le port qui la relie à la ODIN) sont entendus de ceux
//!   qui l'écoutent, chacun sans lui-même ; le port en reçoit tous les autres.
//! - IFB : le programme part vers son port, baissé quand quelqu'un y parle, avec sa voix.
//! - Le port d'un panel (son canal de la ODIN) s'entend toujours.
//! - Un micro coupé ne part nulle part ; personne ne s'entend lui-même.
use std::collections::BTreeMap;

use crate::config::{Settings, Target};

/// Une entrée du mélange.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum In {
    /// Le micro d'un panel.
    Mic(u32),
    /// Ce que la ODIN envoie sur un port.
    Rx(u32),
    /// Le programme d'un IFB (son rang dans les réglages).
    Program(usize),
}

/// Une sortie du mélange.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Out {
    /// Le haut-parleur (le casque) d'un panel.
    Speaker(u32),
    /// Ce qui part vers la ODIN sur un port.
    Tx(u32),
}

/// Ce que fait un panel maintenant (ses touches résolues en cibles).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelLive {
    pub number: u32,
    /// Son port de la ODIN (0 : aucun).
    pub home: u32,
    pub talks: Vec<Target>,
    pub listens: Vec<Target>,
    pub muted: bool,
}

/// Pour chaque sortie, ses entrées et leur gain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routes(pub BTreeMap<Out, BTreeMap<In, f32>>);

impl Routes {
    fn add(&mut self, out: Out, inp: In, gain: f32) {
        // Personne ne s'entend lui-même.
        if let (Out::Speaker(a), In::Mic(b)) = (out, inp) {
            if a == b {
                return;
            }
        }
        let g = self.0.entry(out).or_default().entry(inp).or_insert(0.0);
        *g = g.max(gain);
    }

    pub fn of(&self, out: Out) -> Option<&BTreeMap<In, f32>> {
        self.0.get(&out).filter(|m| !m.is_empty())
    }
}

/// Qui parle sur une partyline ou un IFB (micros ouverts seulement).
fn talkers<'a>(panels: &'a [PanelLive], t: &'a Target) -> impl Iterator<Item = u32> + 'a {
    panels
        .iter()
        .filter(move |p| !p.muted && p.talks.contains(t))
        .map(|p| p.number)
}

/// Les entrées d'une partyline : ceux qui y parlent, et le port qui la relie à la ODIN.
pub fn pl_inputs(set: &Settings, panels: &[PanelLive], alias: &str) -> Vec<In> {
    let t = Target::Pl(alias.to_string());
    let mut v: Vec<In> = talkers(panels, &t).map(In::Mic).collect();
    if let Some(l) = set.partyline(alias).filter(|l| l.port > 0) {
        v.push(In::Rx(l.port));
    }
    v
}

/// Les entrées d'un IFB et leur gain : son programme (baissé si on y parle), ceux qui y parlent.
pub fn ifb_inputs(set: &Settings, panels: &[PanelLive], alias: &str) -> Vec<(In, f32)> {
    let Some((i, ifb)) = set.ifb(alias) else { return Vec::new() };
    let t = Target::Ifb(alias.to_string());
    let mut v: Vec<(In, f32)> = talkers(panels, &t).map(|p| (In::Mic(p), 1.0)).collect();
    let g = if v.is_empty() { 1.0 } else { ifb.dim_gain() };
    if !ifb.program.is_empty() && g > 0.0 {
        v.push((In::Program(i), g));
    }
    v
}

/// Le routage de tous les panels.
pub fn routes(set: &Settings, panels: &[PanelLive]) -> Routes {
    let mut r = Routes::default();
    for p in panels {
        let me = Out::Speaker(p.number);
        if p.home > 0 && set.port(p.home).is_some() {
            r.add(me, In::Rx(p.home), 1.0);
        }
        for t in p.listens.iter().filter(|t| set.has(t)) {
            match t {
                Target::Port(n) => r.add(me, In::Rx(*n), 1.0),
                Target::Panel(q) => r.add(me, In::Mic(*q), 1.0),
                Target::Pl(a) => {
                    for i in pl_inputs(set, panels, a) {
                        r.add(me, i, 1.0);
                    }
                }
                Target::Ifb(a) => {
                    for (i, g) in ifb_inputs(set, panels, a) {
                        r.add(me, i, g);
                    }
                }
            }
        }
        if p.muted {
            continue;
        }
        for t in p.talks.iter().filter(|t| set.has(t)) {
            match t {
                Target::Port(n) => r.add(Out::Tx(*n), In::Mic(p.number), 1.0),
                Target::Panel(q) => r.add(Out::Speaker(*q), In::Mic(p.number), 1.0),
                // Partylines et IFB : plus bas, une fois pour tous.
                Target::Pl(_) | Target::Ifb(_) => {}
            }
        }
    }
    // Le port d'une partyline reçoit ceux qui y parlent (pas lui-même).
    for l in set.partylines.iter().filter(|l| l.port > 0) {
        for i in pl_inputs(set, panels, &l.alias) {
            if i != In::Rx(l.port) {
                r.add(Out::Tx(l.port), i, 1.0);
            }
        }
    }
    // Le port d'un IFB (l'oreillette) reçoit son programme et ceux qui y parlent.
    for l in set.ifbs.iter().filter(|l| l.port > 0) {
        for (i, g) in ifb_inputs(set, panels, &l.alias) {
            r.add(Out::Tx(l.port), i, g);
        }
    }
    r.0.retain(|_, m| !m.is_empty());
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Ifb, PanelDef, Partyline, Port};

    fn set() -> Settings {
        let port = |n| Port { number: n, ..Default::default() };
        Settings {
            ports: vec![port(1), port(2), port(3), port(107), port(108)],
            panels: vec![
                PanelDef { number: 7, port: 107, ..Default::default() },
                PanelDef { number: 8, port: 108, ..Default::default() },
                PanelDef { number: 9, ..Default::default() },
            ],
            partylines: vec![Partyline { alias: "PL 1".into(), port: 3, ..Default::default() }],
            ifbs: vec![Ifb {
                alias: "IFB 1".into(),
                program: "2110/pgm".into(),
                port: 2,
                dim: -20.0,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn panel(n: u32, home: u32, talks: &[&str], listens: &[&str]) -> PanelLive {
        PanelLive {
            number: n,
            home,
            talks: talks.iter().map(|t| t.parse().unwrap()).collect(),
            listens: listens.iter().map(|t| t.parse().unwrap()).collect(),
            muted: false,
        }
    }

    fn ins(r: &Routes, o: Out) -> Vec<(In, f32)> {
        r.of(o).map(|m| m.iter().map(|(i, g)| (*i, *g)).collect()).unwrap_or_default()
    }

    #[test]
    fn home_port_is_always_heard() {
        let r = routes(&set(), &[panel(7, 107, &[], &[])]);
        assert_eq!(ins(&r, Out::Speaker(7)), vec![(In::Rx(107), 1.0)]);
        assert!(r.of(Out::Tx(107)).is_none());
    }

    #[test]
    fn talk_and_listen_to_a_port() {
        let r = routes(&set(), &[panel(7, 0, &["port:1"], &["port:1"])]);
        assert_eq!(ins(&r, Out::Tx(1)), vec![(In::Mic(7), 1.0)]);
        assert_eq!(ins(&r, Out::Speaker(7)), vec![(In::Rx(1), 1.0)]);
        // Un port qui n'existe pas : rien.
        let r = routes(&set(), &[panel(7, 0, &["port:55"], &["port:55"])]);
        assert!(r.of(Out::Tx(55)).is_none() && r.of(Out::Speaker(7)).is_none());
    }

    #[test]
    fn panel_to_panel() {
        let r = routes(&set(), &[panel(7, 0, &["panel:8"], &[]), panel(8, 0, &[], &["panel:7"])]);
        // 8 entend 7 parce que 7 lui parle, et parce qu'il l'écoute : une seule fois.
        assert_eq!(ins(&r, Out::Speaker(8)), vec![(In::Mic(7), 1.0)]);
        assert!(r.of(Out::Speaker(7)).is_none());
        // Parler à soi-même : rien.
        let r = routes(&set(), &[panel(7, 0, &["panel:7"], &["panel:7"])]);
        assert!(r.of(Out::Speaker(7)).is_none());
    }

    #[test]
    fn muted_mic_goes_nowhere() {
        let mut p = panel(7, 0, &["port:1", "panel:8", "pl:PL 1"], &["port:1"]);
        p.muted = true;
        let r = routes(&set(), &[p, panel(8, 0, &[], &["pl:PL 1"])]);
        assert!(r.of(Out::Tx(1)).is_none());
        assert_eq!(ins(&r, Out::Speaker(7)), vec![(In::Rx(1), 1.0)]);
        // 8 n'entend que le port de la partyline.
        assert_eq!(ins(&r, Out::Speaker(8)), vec![(In::Rx(3), 1.0)]);
    }

    #[test]
    fn partyline_is_mix_minus() {
        let r = routes(
            &set(),
            &[
                panel(7, 0, &["pl:PL 1"], &["pl:PL 1"]),
                panel(8, 0, &["pl:PL 1"], &["pl:PL 1"]),
                panel(9, 0, &[], &["pl:PL 1"]),
            ],
        );
        assert_eq!(ins(&r, Out::Speaker(7)), vec![(In::Mic(8), 1.0), (In::Rx(3), 1.0)]);
        assert_eq!(ins(&r, Out::Speaker(8)), vec![(In::Mic(7), 1.0), (In::Rx(3), 1.0)]);
        assert_eq!(
            ins(&r, Out::Speaker(9)),
            vec![(In::Mic(7), 1.0), (In::Mic(8), 1.0), (In::Rx(3), 1.0)]
        );
        // Le port de la partyline : ceux qui parlent, pas lui-même.
        assert_eq!(ins(&r, Out::Tx(3)), vec![(In::Mic(7), 1.0), (In::Mic(8), 1.0)]);
    }

    #[test]
    fn ifb_dims_its_program() {
        let r = routes(&set(), &[panel(7, 0, &[], &[])]);
        assert_eq!(ins(&r, Out::Tx(2)), vec![(In::Program(0), 1.0)]);
        let r = routes(&set(), &[panel(7, 0, &["ifb:IFB 1"], &[]), panel(8, 0, &[], &["ifb:IFB 1"])]);
        let tx = ins(&r, Out::Tx(2));
        assert_eq!(tx[0], (In::Mic(7), 1.0));
        assert_eq!(tx[1].0, In::Program(0));
        assert!((tx[1].1 - 0.1).abs() < 1e-4);
        assert_eq!(ins(&r, Out::Speaker(8)), tx);
    }

    #[test]
    fn group_talks_to_all() {
        let r = routes(&set(), &[panel(7, 0, &["port:1", "port:2", "panel:9"], &[])]);
        assert_eq!(ins(&r, Out::Tx(1)), vec![(In::Mic(7), 1.0)]);
        assert_eq!(ins(&r, Out::Speaker(9)), vec![(In::Mic(7), 1.0)]);
        // Le port 2 est celui de l'IFB : son programme, et la voix.
        assert_eq!(ins(&r, Out::Tx(2)), vec![(In::Mic(7), 1.0), (In::Program(0), 1.0)]);
    }
}
