//! Les réglages d'Intercom. Dans le Core (`/strata/settings`) : la matrice (son nom), ses canaux
//! (les ports 4 fils de la ODIN : le flux ST 2110-30 reçu, celui envoyé, et le canal de chacun),
//! les panels (leur port, à qui ils vont), les partylines et les IFB. Dans Intercom : les touches
//! de chaque panel (`keys.json`), réglées par ceux qui ont le droit `intercom.setup`.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};

/// Pages d'un panel, touches par page (8 × 4).
pub const PAGES: usize = 3;
pub const KEYS: usize = 32;

/// Un canal de la matrice : un port 4 fils de la ODIN, en ST 2110-30. `rx` : le flux reçu de la
/// ODIN (ce qu'on entend), `tx` : le flux envoyé à la ODIN (ce qu'on lui dit) ; leurs noms MXL
/// (`2110/<flux>`) et le canal de chacun (1…).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Port {
    pub number: u32,
    pub name: String,
    pub rx: String,
    pub rx_ch: u32,
    pub tx: String,
    pub tx_ch: u32,
}

/// Un panel virtuel : son numéro, son nom, son port de la ODIN (0 : aucun), et à qui il va (un
/// compte, un groupe ; ni l'un ni l'autre : à tous).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PanelDef {
    pub number: u32,
    pub name: String,
    pub port: u32,
    pub user: String,
    pub group: String,
}

/// Une partyline de Strata, reliée ou non à un port de la ODIN (une partyline de la ODIN).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Partyline {
    pub alias: String,
    pub name: String,
    pub port: u32,
}

/// Un IFB : un programme (flux son du serveur et son canal) envoyé à un port (l'oreillette),
/// baissé de `dim` dB quand on parle dedans (-60 ou moins : coupé).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Ifb {
    pub alias: String,
    pub name: String,
    pub program: String,
    pub program_ch: u32,
    pub port: u32,
    pub dim: f32,
}

impl Default for Ifb {
    fn default() -> Self {
        Ifb {
            alias: String::new(),
            name: String::new(),
            program: String::new(),
            program_ch: 1,
            port: 0,
            dim: -20.0,
        }
    }
}

impl Ifb {
    /// Le gain du programme quand quelqu'un parle.
    pub fn dim_gain(&self) -> f32 {
        if self.dim <= -60.0 {
            0.0
        } else {
            10f32.powf(self.dim.min(0.0) / 20.0)
        }
    }
}

/// Les réglages faits dans le Core (`settings.json`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Le nom de la matrice (« ODIN 1 »).
    pub matrix: String,
    /// Le lien avec elle (« ST 2110-30 »).
    pub link: String,
    /// Le seuil d'un appel venu d'un port (dBFS).
    pub vox: f32,
    pub ports: Vec<Port>,
    pub panels: Vec<PanelDef>,
    pub partylines: Vec<Partyline>,
    pub ifbs: Vec<Ifb>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            matrix: "ODIN 1".into(),
            link: "ST 2110-30".into(),
            vox: -40.0,
            ports: Vec::new(),
            panels: Vec::new(),
            partylines: Vec::new(),
            ifbs: Vec::new(),
        }
    }
}

fn load_json<T: for<'a> Deserialize<'a> + Default>(file: &Path) -> T {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_json<T: Serialize>(file: &Path, v: &T) -> std::io::Result<()> {
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap_or_default())?;
    std::fs::rename(tmp, file)
}

impl Settings {
    fn file(dir: &Path) -> PathBuf {
        dir.join("settings.json")
    }

    pub fn load(dir: &Path) -> Settings {
        let mut s: Settings = load_json(&Self::file(dir));
        s.clamp();
        s
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        save_json(&Self::file(dir), self)
    }

    /// Des réglages qui se tiennent : numéros uniques et non nuls, canaux à partir de 1, alias
    /// uniques.
    pub fn clamp(&mut self) {
        self.matrix = self.matrix.trim().to_string();
        if self.matrix.is_empty() {
            self.matrix = "ODIN 1".into();
        }
        self.link = self.link.trim().to_string();
        if !self.vox.is_finite() {
            self.vox = -40.0;
        }
        self.vox = self.vox.clamp(-70.0, -10.0);
        let mut seen = Vec::new();
        self.ports.retain(|p| p.number > 0 && !seen.contains(&p.number) && {
            seen.push(p.number);
            true
        });
        for p in &mut self.ports {
            p.name = p.name.trim().to_string();
            p.rx = p.rx.trim().to_string();
            p.tx = p.tx.trim().to_string();
            p.rx_ch = p.rx_ch.max(1);
            p.tx_ch = p.tx_ch.max(1);
        }
        let ports: Vec<u32> = self.ports.iter().map(|p| p.number).collect();
        let mut seen = Vec::new();
        self.panels.retain(|p| p.number > 0 && !seen.contains(&p.number) && {
            seen.push(p.number);
            true
        });
        for p in &mut self.panels {
            p.name = p.name.trim().to_string();
            if !ports.contains(&p.port) {
                p.port = 0;
            }
        }
        let mut seen: Vec<String> = Vec::new();
        self.partylines.retain(|l| {
            let a = l.alias.trim().to_string();
            !a.is_empty() && !seen.contains(&a) && {
                seen.push(a);
                true
            }
        });
        for l in &mut self.partylines {
            l.alias = l.alias.trim().to_string();
            l.name = l.name.trim().to_string();
            if !ports.contains(&l.port) {
                l.port = 0;
            }
        }
        let mut seen: Vec<String> = Vec::new();
        self.ifbs.retain(|l| {
            let a = l.alias.trim().to_string();
            !a.is_empty() && !seen.contains(&a) && {
                seen.push(a);
                true
            }
        });
        for l in &mut self.ifbs {
            l.alias = l.alias.trim().to_string();
            l.name = l.name.trim().to_string();
            l.program = l.program.trim().to_string();
            l.program_ch = l.program_ch.max(1);
            if !l.dim.is_finite() {
                l.dim = -20.0;
            }
            if !ports.contains(&l.port) {
                l.port = 0;
            }
        }
    }

    pub fn port(&self, n: u32) -> Option<&Port> {
        self.ports.iter().find(|p| p.number == n)
    }

    pub fn panel(&self, n: u32) -> Option<&PanelDef> {
        self.panels.iter().find(|p| p.number == n)
    }

    pub fn partyline(&self, alias: &str) -> Option<&Partyline> {
        self.partylines.iter().find(|l| l.alias == alias)
    }

    pub fn ifb(&self, alias: &str) -> Option<(usize, &Ifb)> {
        self.ifbs.iter().enumerate().find(|(_, l)| l.alias == alias)
    }

    /// La cible existe-t-elle encore ?
    pub fn has(&self, t: &Target) -> bool {
        match t {
            Target::Port(n) => self.port(*n).is_some(),
            Target::Panel(n) => self.panel(*n).is_some(),
            Target::Pl(a) => self.partyline(a).is_some(),
            Target::Ifb(a) => self.ifb(a).is_some(),
        }
    }

    /// Le nom court d'une cible (celui d'un appel quand la touche n'en dit pas).
    pub fn alias_of(&self, t: &Target) -> String {
        match t {
            Target::Port(n) => self
                .port(*n)
                .map(|p| if p.name.is_empty() { format!("PORT {n}") } else { p.name.clone() })
                .unwrap_or_else(|| format!("PORT {n}")),
            Target::Panel(n) => self
                .panel(*n)
                .map(|p| if p.name.is_empty() { format!("PANEL {n}") } else { p.name.clone() })
                .unwrap_or_else(|| format!("PANEL {n}")),
            Target::Pl(a) | Target::Ifb(a) => a.clone(),
        }
    }
}

/// Ce qu'une touche joint : un port de la ODIN, un autre panel, une partyline, un IFB.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Target {
    Port(u32),
    Panel(u32),
    Pl(String),
    Ifb(String),
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Port(n) => write!(f, "port:{n}"),
            Target::Panel(n) => write!(f, "panel:{n}"),
            Target::Pl(a) => write!(f, "pl:{a}"),
            Target::Ifb(a) => write!(f, "ifb:{a}"),
        }
    }
}

impl FromStr for Target {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (k, v) = s.split_once(':').ok_or_else(|| format!("bad target {s}"))?;
        let num = || v.trim().parse::<u32>().map_err(|_| format!("bad target {s}"));
        match k {
            "port" => Ok(Target::Port(num()?)),
            "panel" => Ok(Target::Panel(num()?)),
            "pl" if !v.trim().is_empty() => Ok(Target::Pl(v.trim().to_string())),
            "ifb" if !v.trim().is_empty() => Ok(Target::Ifb(v.trim().to_string())),
            _ => Err(format!("bad target {s}")),
        }
    }
}

impl TryFrom<String> for Target {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<Target> for String {
    fn from(t: Target) -> String {
        t.to_string()
    }
}

/// Ce que montre une touche sous ses voyants.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Un port ou un panel.
    #[default]
    Direct,
    Pl,
    Ifb,
    /// Un port relié à un hybride téléphonique.
    Tel,
    /// Plusieurs cibles à la fois.
    Grp,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Direct => "",
            Kind::Pl => "PL",
            Kind::Ifb => "IFB",
            Kind::Tel => "TEL",
            Kind::Grp => "GRP",
        }
    }
}

/// Une touche d'un panel : son alias (l'afficheur), son nom, son type, ses cibles.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Key {
    pub alias: String,
    pub name: String,
    pub kind: Kind,
    pub targets: Vec<Target>,
}

impl Key {
    /// Une touche qui se tient : un alias court, des cibles qui vont avec son type.
    pub fn check(mut self) -> Result<Key, String> {
        self.alias = self.alias.trim().chars().take(10).collect();
        self.name = self.name.trim().chars().take(40).collect();
        let mut t = Vec::new();
        for x in self.targets {
            if !t.contains(&x) {
                t.push(x);
            }
        }
        self.targets = t;
        if self.targets.is_empty() {
            return Err("a key needs a target".into());
        }
        let ok = match self.kind {
            Kind::Direct => {
                self.targets.len() == 1
                    && matches!(self.targets[0], Target::Port(_) | Target::Panel(_))
            }
            Kind::Tel => self.targets.len() == 1 && matches!(self.targets[0], Target::Port(_)),
            Kind::Pl => self.targets.len() == 1 && matches!(self.targets[0], Target::Pl(_)),
            Kind::Ifb => self.targets.len() == 1 && matches!(self.targets[0], Target::Ifb(_)),
            Kind::Grp => true,
        };
        if !ok {
            return Err("this target does not go with this type of key".into());
        }
        if self.alias.is_empty() {
            return Err("a key needs an alias".into());
        }
        Ok(self)
    }
}

/// Les touches de tous les panels (`keys.json`) : par panel, ses pages, `KEYS` places chacune.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Keys(pub BTreeMap<u32, Vec<Vec<Option<Key>>>>);

impl Keys {
    fn file(dir: &Path) -> PathBuf {
        dir.join("keys.json")
    }

    pub fn load(dir: &Path) -> Keys {
        load_json(&Self::file(dir))
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        save_json(&Self::file(dir), self)
    }

    /// La touche d'une place (page × `KEYS` + rang).
    pub fn get(&self, panel: u32, slot: usize) -> Option<&Key> {
        self.0
            .get(&panel)?
            .get(slot / KEYS)?
            .get(slot % KEYS)?
            .as_ref()
    }

    pub fn set(&mut self, panel: u32, slot: usize, key: Option<Key>) -> Result<(), String> {
        if slot >= PAGES * KEYS {
            return Err("no such key".into());
        }
        let pages = self.0.entry(panel).or_default();
        while pages.len() < PAGES {
            pages.push(Vec::new());
        }
        let page = &mut pages[slot / KEYS];
        while page.len() < KEYS {
            page.push(None);
        }
        page[slot % KEYS] = key;
        Ok(())
    }

    /// Combien de touches a ce panel.
    pub fn count(&self, panel: u32) -> usize {
        self.slots(panel).iter().flatten().count()
    }

    /// Combien de touches, tous panels confondus, joignent cette cible.
    pub fn uses(&self, t: &Target) -> usize {
        self.0.values().flatten().flatten().flatten().filter(|k| k.targets.contains(t)).count()
    }

    /// Échange deux places d'un panel (une touche déplacée sur une place vide, ou sur une autre).
    pub fn swap(&mut self, panel: u32, a: usize, b: usize) -> Result<(), String> {
        let (x, y) = (self.get(panel, a).cloned(), self.get(panel, b).cloned());
        self.set(panel, a, y)?;
        self.set(panel, b, x)
    }

    /// Les touches de `from` posées sur `to`, à la place des siennes ; pas celle qui joindrait
    /// `to` lui-même.
    pub fn copy(&mut self, from: u32, to: u32) {
        let mut pages = self.0.get(&from).cloned().unwrap_or_default();
        for k in pages.iter_mut().flatten() {
            if let Some(x) = k {
                x.targets.retain(|t| *t != Target::Panel(to));
                if x.targets.is_empty() {
                    *k = None;
                }
            }
        }
        self.0.insert(to, pages);
    }

    /// Une cible a changé de nom ou de numéro (`to`), ou n'existe plus (None) : ses touches
    /// suivent ; celle qui ne joint plus rien est effacée.
    pub fn retarget(&mut self, from: &Target, to: Option<&Target>) {
        for k in self.0.values_mut().flatten().flatten() {
            let Some(x) = k.as_mut().filter(|x| x.targets.contains(from)) else { continue };
            match to {
                Some(t) => x.targets.iter_mut().filter(|y| *y == from).for_each(|y| *y = t.clone()),
                None => x.targets.retain(|y| y != from),
            }
            if x.targets.is_empty() {
                *k = None;
            }
        }
    }

    /// Les touches d'un panel, toutes les places (vides : None).
    pub fn slots(&self, panel: u32) -> Vec<Option<&Key>> {
        (0..PAGES * KEYS).map(|s| self.get(panel, s)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_read_and_write() {
        for s in ["port:107", "panel:7", "pl:PL 1", "ifb:IFB 1"] {
            assert_eq!(s.parse::<Target>().unwrap().to_string(), s);
        }
        assert!("port:x".parse::<Target>().is_err());
        assert!("pl:".parse::<Target>().is_err());
        let k: Key = serde_json::from_str(r#"{"alias":"DIR","kind":"direct","targets":["port:12"]}"#)
            .unwrap();
        assert_eq!(k.targets, vec![Target::Port(12)]);
        assert_eq!(serde_json::to_value(&k).unwrap()["targets"][0], "port:12");
    }

    #[test]
    fn keys_go_with_their_type() {
        let key = |kind, t: &[&str]| Key {
            alias: " dir ".into(),
            name: String::new(),
            kind,
            targets: t.iter().map(|x| x.parse().unwrap()).collect(),
        };
        assert_eq!(key(Kind::Direct, &["port:1"]).check().unwrap().alias, "dir");
        assert!(key(Kind::Direct, &["pl:A"]).check().is_err());
        assert!(key(Kind::Pl, &["pl:A"]).check().is_ok());
        assert!(key(Kind::Tel, &["panel:2"]).check().is_err());
        assert!(key(Kind::Grp, &["port:1", "panel:2", "port:1"]).check().unwrap().targets.len() == 2);
        assert!(key(Kind::Grp, &[]).check().is_err());
    }

    #[test]
    fn settings_hold_together() {
        let mut s = Settings {
            ports: vec![
                Port { number: 107, rx_ch: 0, ..Default::default() },
                Port { number: 107, ..Default::default() },
                Port { number: 0, ..Default::default() },
            ],
            panels: vec![PanelDef { number: 7, port: 99, ..Default::default() }],
            partylines: vec![
                Partyline { alias: " PL 1 ".into(), port: 107, ..Default::default() },
                Partyline { alias: "PL 1".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        s.clamp();
        assert_eq!(s.ports.len(), 1);
        assert_eq!(s.ports[0].rx_ch, 1);
        assert_eq!(s.panels[0].port, 0);
        assert_eq!(s.partylines.len(), 1);
        assert_eq!((s.partylines[0].alias.as_str(), s.partylines[0].port), ("PL 1", 107));
        let i = Ifb { dim: -20.0, ..Default::default() };
        assert!((i.dim_gain() - 0.1).abs() < 1e-4);
        assert_eq!(Ifb { dim: -80.0, ..Default::default() }.dim_gain(), 0.0);
    }

    #[test]
    fn keys_move_copy_and_follow_their_target() {
        let key = |a: &str, t: &[Target]| Some(Key { alias: a.into(), kind: Kind::Grp, targets: t.to_vec(), ..Default::default() });
        let mut k = Keys::default();
        k.set(1, 0, key("A", &[Target::Port(5)])).unwrap();
        k.set(1, 1, key("B", &[Target::Panel(2)])).unwrap();
        k.set(1, 2, key("C", &[Target::Port(5), Target::Panel(2)])).unwrap();
        k.swap(1, 0, 40).unwrap();
        assert!(k.get(1, 0).is_none() && k.get(1, 40).unwrap().alias == "A");
        assert!(k.swap(1, 0, PAGES * KEYS).is_err());
        assert_eq!((k.count(1), k.uses(&Target::Port(5))), (3, 2));
        // La copie n'a pas de touche vers elle-même.
        k.copy(1, 2);
        assert_eq!(k.count(2), 2);
        assert_eq!(k.get(2, 2).unwrap().targets, vec![Target::Port(5)]);
        // Un port renuméroté est suivi ; supprimé, ses touches s'effacent, un groupe garde le reste.
        k.retarget(&Target::Port(5), Some(&Target::Port(6)));
        assert_eq!(k.get(1, 40).unwrap().targets, vec![Target::Port(6)]);
        k.retarget(&Target::Port(6), None);
        assert!(k.get(1, 40).is_none());
        assert_eq!(k.get(1, 2).unwrap().targets, vec![Target::Panel(2)]);
    }

    #[test]
    fn key_places() {
        let mut k = Keys::default();
        let key = Key { alias: "A".into(), targets: vec![Target::Port(1)], ..Default::default() };
        k.set(7, 40, Some(key.clone())).unwrap();
        assert_eq!(k.get(7, 40), Some(&key));
        assert_eq!(k.get(7, 41), None);
        assert!(k.set(7, PAGES * KEYS, None).is_err());
        assert_eq!(k.slots(7).iter().filter(|x| x.is_some()).count(), 1);
        let j = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<Keys>(&j).unwrap(), k);
    }
}
