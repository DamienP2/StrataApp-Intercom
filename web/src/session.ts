// Le panel ouvert : son WebSocket (`/api/ws?panel=7`), son état, ses niveaux, et le son qui y
// passe. Le micro ne part que quand on parle (et pas micro coupé) ; la connexion perdue revient
// seule.
import { create } from 'zustand';
import { toast } from '@strata/ui';
import { audio } from './audio';
import { serverError } from './errors';
import type { Cmd, PanelState } from './types';

interface Ic {
  panel: number | null;
  state: PanelState | null;
  /** Les niveaux de chaque touche et de chaque partyline (0 à 100). */
  lv: number[];
  pl: number[];
  online: boolean;
}

export const useIc = create<Ic>(() => ({ panel: null, state: null, lv: [], pl: [], online: false }));

let ws: WebSocket | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
let canTalk = false;
/** Où s'ouvre un panel ; `remote/` a sa propre adresse. */
let where = (panel: number) => `/api/ws?panel=${panel}`;
/** Refermé par le serveur, et pourquoi : on ne revient pas tout seul. */
let ended: ((why: string) => void) | null = null;
/** Des appuis en cours (le micro part avant que le serveur le dise). */
let pressing = 0;

function sending(): boolean {
  const st = useIc.getState().state;
  if (!canTalk || !st || st.muted) return false;
  return pressing > 0 || st.talking;
}

audio.onMic = (ab) => {
  // Un réseau trop lent : on laisse tomber plutôt que d'accumuler du retard.
  if (ws?.readyState === WebSocket.OPEN && sending() && ws.bufferedAmount < 32_000) ws.send(ab);
};

function connect(panel: number) {
  clearTimeout(timer);
  const sock = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}${where(panel)}`);
  sock.binaryType = 'arraybuffer';
  ws = sock;
  sock.onopen = () => useIc.setState({ online: true });
  sock.onclose = () => {
    if (ws !== sock) return;
    ws = null;
    useIc.setState({ online: false, lv: [], pl: [] });
    timer = setTimeout(() => connect(panel), 1500);
  };
  sock.onmessage = (e) => {
    if (e.data instanceof ArrayBuffer) {
      if (new Uint8Array(e.data, 0, 1)[0] === 2) audio.feed(e.data);
      return;
    }
    let m: { t?: string; error?: string; why?: string; lv?: number[]; pl?: number[] } & Partial<PanelState>;
    try {
      m = JSON.parse(e.data as string);
    } catch {
      return;
    }
    if (m.t === 'state') {
      const st = m as PanelState;
      useIc.setState({ state: st });
      audio.setTalking(st.talking);
    } else if (m.t === 'lv') {
      useIc.setState({ lv: m.lv ?? [], pl: m.pl ?? [] });
    } else if (m.t === 'end') {
      closePanel();
      ended?.(m.why ?? '');
    } else if (m.t === 'error' && m.error) {
      toast(serverError(m.error), 'error');
    }
  };
}

/** Ouvre un panel à distance (`remote/`), par son adresse. */
export function openRemote(path: string, onEnd: (why: string) => void) {
  where = () => path;
  ended = onEnd;
  openPanel(0, true);
}

export const closePanel = () => openPanel(null, false);

/** Ouvre un panel (null : aucun). */
export function openPanel(panel: number | null, talk: boolean) {
  canTalk = talk;
  if (useIc.getState().panel === panel && (ws || panel === null)) return;
  const old = ws;
  ws = null;
  old?.close();
  clearTimeout(timer);
  useIc.setState({ panel, state: null, lv: [], pl: [], online: false });
  if (panel !== null) connect(panel);
}

export function send(cmd: Cmd) {
  if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify(cmd));
}

/** Un appui sur une touche parler commence, ou finit. */
export function press(on: boolean) {
  pressing = Math.max(0, pressing + (on ? 1 : -1));
}
