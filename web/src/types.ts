// Ce que le serveur d'Intercom donne à l'interface.

/** Ce que la personne peut faire. */
export interface Rights {
  access: boolean;
  talk: boolean;
  /** Changer les touches de ses panels ; des autres. */
  keys: boolean;
  keysAll: boolean;
  /** La matrice, ses ports, les IFB ; les panels ; les partylines. */
  routing: boolean;
  panels: boolean;
  lines: boolean;
}

export interface Me {
  user: { id: string; name: string; display: string; admin: boolean; lang: string; theme: string };
  rights: Rights;
  version: string;
  server: string;
  timezone: string | null;
  now: number;
  cockpit: string | null;
}

export type KeyKind = 'direct' | 'pl' | 'ifb' | 'tel' | 'grp';

/** Une touche telle que la décrit l'éditeur. */
export interface KeyDef {
  alias: string;
  name: string;
  kind: KeyKind;
  targets: string[];
  /** Ce qu'elle permet ; pas dit : les deux. */
  canTalk?: boolean;
  canListen?: boolean;
}

/** Une touche du panel et ses voyants. */
export interface KeyView extends KeyDef {
  type: string;
  talk: boolean;
  listen: boolean;
  call: boolean;
}

export interface Who {
  number: number;
  name: string;
}

export interface PlView {
  canTalk: boolean;
  canListen: boolean;
  alias: string;
  name: string;
  port: number;
  talk: boolean;
  listen: boolean;
  talkers: Who[];
  listeners: Who[];
}

export interface CallView {
  at: number;
  alias: string;
  state: 'active' | 'answered' | 'missed';
  answered: boolean;
}

export type MatrixState = 'ok' | 'partial' | 'down' | 'off';

export interface PanelState {
  gone?: boolean;
  panel: { number: number; name: string; port: number; portName: string };
  matrix: { name: string; link: string; state: MatrixState };
  /** Les compteurs du son, depuis le lancement : blocs en retard, trous, blocs manqués. */
  audio?: { late: number; holes: number; underruns: number; realtime: boolean };
  pages: number;
  perPage: number;
  keys: (KeyView | null)[];
  muted: boolean;
  talking: boolean;
  reply: { alias: string; at: number; on: boolean; active: boolean; can: boolean } | null;
  /** À qui il parle, qui il écoute, toutes pages confondues. */
  active: { target: string; alias: string; talk: boolean; listen: boolean; canTalk: boolean; canListen: boolean }[];
  calls: CallView[];
  partylines: PlView[];
}

export interface PanelItem {
  number: number;
  name: string;
  port: number;
  mine: boolean;
  /** Elle peut en changer les touches. */
  edit: boolean;
}

export interface Panels {
  matrix: { name: string; link: string };
  panels: PanelItem[];
}

export interface SetupChoices {
  ports: { number: number; name: string }[];
  /** `edit` : elle peut en changer les touches. */
  panels: { number: number; name: string; edit: boolean }[];
  partylines: { alias: string; name: string }[];
  ifbs: { alias: string; name: string }[];
  pages: number;
  perPage: number;
}

export type Cmd =
  | { op: 'talk'; slot: number; on: boolean }
  | { op: 'listen'; slot: number; on: boolean }
  | { op: 'answer'; slot: number }
  | { op: 'reply'; on: boolean }
  | { op: 'mute'; on: boolean }
  | { op: 'allOff' }
  | { op: 'targetTalk'; target: string; on: boolean }
  | { op: 'targetListen'; target: string; on: boolean }
  | { op: 'plTalk'; alias: string; on: boolean }
  | { op: 'plListen'; alias: string; on: boolean };

/** Un son routé dans le Core ; `channels` 0 : pas su ; `from` : son type (2110, SDI…). */
export type Sound = { key: string; label: string; from: string; channels: number } | null;

export interface PortDef {
  number: number;
  name: string;
  rx: Sound;
  rxCh: number;
  tx: Sound;
  txCh: number;
  /** Les touches qui le joignent. */
  uses: number;
}
export interface PanelDef {
  number: number;
  name: string;
  port: number;
  user: string;
  group: string;
  /** À distance : le chemin de son adresse ; null, non. Ouvert de dehors depuis (secondes). */
  remote: string | null;
  away: number | null;
  keys: number;
  /** Elle peut en changer les touches. */
  edit: boolean;
  open: string[];
  uses: number;
}
export interface LineDef {
  alias: string;
  name: string;
  port: number;
  uses: number;
}
export interface IfbDef extends LineDef {
  program: Sound;
  programCh: number;
  dim: number;
}
/** Ce qu'un panel peut faire avec une cible ; `group…` : la touche de groupe qui le lui donne. */
export interface LinkDef {
  panel: number;
  target: string;
  talk: boolean;
  listen: boolean;
  groupTalk: string | null;
  groupListen: string | null;
}
export interface Config {
  /** Strata Gate, par où passent les panels à distance ; null : le réseau local seulement. */
  gate: { url: string; connected: boolean } | null;
  matrix: string;
  link: string;
  vox: number;
  ports: PortDef[];
  panels: PanelDef[];
  partylines: LineDef[];
  ifbs: IfbDef[];
  links: LinkDef[];
  users: { id: string; name: string }[];
  groups: { id: string; name: string }[];
}
