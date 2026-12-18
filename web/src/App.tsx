// La coquille d'Intercom : la barre du haut (onglets Panel et Partylines, heure, matrice,
// personne), le panel et la colonne de droite au bureau ; le panel seul au téléphone. La page
// « Touches » des réglages du Core (`/touches`) : l'éditeur des touches.
import { useEffect, useState } from 'react';
import { Activity, LayoutGrid, SlidersHorizontal } from 'lucide-react';
import { Dropdown, Empty, TopBar, UserMenu, setLang, setTheme, type ThemePref } from '@strata/ui';
import { api } from './api';
import { audio } from './audio';
import { Clock, setServerNow } from './clock';
import { KeyEditor } from './KeyEditor';
import { EditToggle, KeyGrid, Pages, PanelSwitch } from './Panel';
import { Partylines } from './Partylines';
import { Phone } from './Phone';
import { MatrixPill } from './Pill';
import { usePoll } from './poll';
import { openPanel, useIc } from './session';
import { Side } from './Side';
import type { Me, Panels, PanelState } from './types';

const PANEL_KEY = 'intercom.panel';

function storedPanel(): number | null {
  try {
    const v = Number(localStorage.getItem(PANEL_KEY));
    return Number.isFinite(v) && v > 0 ? v : null;
  } catch {
    return null;
  }
}

function keepPanel(n: number) {
  try {
    localStorage.setItem(PANEL_KEY, String(n));
  } catch {
    /* rien à garder */
  }
}

/** L'écran est-il celui d'un téléphone ? */
function useNarrow(): boolean {
  const q = '(max-width: 760px)';
  const [n, setN] = useState(() => matchMedia(q).matches);
  useEffect(() => {
    const m = matchMedia(q);
    const on = () => setN(m.matches);
    m.addEventListener('change', on);
    return () => m.removeEventListener('change', on);
  }, []);
  return n;
}

export function App() {
  const [me, setMe] = useState<Me | null>(null);
  useEffect(() => {
    api<Me>('GET', '/api/me')
      .then((m) => {
        setServerNow(m.now);
        setLang('fr');
        if (m.user.theme) setTheme(m.user.theme as ThemePref);
        setMe(m);
      })
      .catch(() => setTimeout(() => location.reload(), 3000));
  }, []);
  if (!me) return null;
  if (location.pathname.startsWith('/touches')) return <KeysPage />;
  return <Main me={me} />;
}

/** Le panel choisi : celui gardé dans ce navigateur s'il est permis, sinon le sien, sinon le premier. */
function usePanel(list: Panels | null, talk: boolean): [number | null, (n: number) => void] {
  const [want, setWant] = useState<number | null>(storedPanel);
  const panels = list?.panels ?? [];
  const n = panels.some((p) => p.number === want) ? want : (panels.find((p) => p.mine) ?? panels[0])?.number ?? null;
  useEffect(() => {
    if (list) openPanel(n, talk);
  }, [n, talk, list === null]);
  return [
    n,
    (x: number) => {
      keepPanel(x);
      setWant(x);
    },
  ];
}

function Main({ me }: { me: Me }) {
  const [list] = usePoll<Panels>('/api/panels', 10_000);
  const [panel, pick] = usePanel(list, me.rights.talk);
  const st = useIc((s) => s.state);
  const online = useIc((s) => s.online);
  const narrow = useNarrow();
  const [tab, setTab] = useState<'panel' | 'pl'>('panel');
  const [page, setPage] = useState(0);
  const [edit, setEdit] = useState(false);
  const [editing, setEditing] = useState<number | null>(null);
  // Le son démarre au premier geste (le navigateur l'exige) ; le micro, pour qui peut parler.
  useEffect(() => {
    const go = () => void audio.start(me.rights.talk);
    document.addEventListener('pointerdown', go, { capture: true });
    return () => document.removeEventListener('pointerdown', go, { capture: true });
  }, [me.rights.talk]);
  useEffect(() => setPage(0), [panel]);
  const live = st && !st.gone && st.panel.number === panel ? st : null;
  const canTalk = me.rights.talk;
  const panels = list?.panels ?? [];
  const user = <UserMenu name={me.user.display || me.user.name} role={me.user.admin ? 'Administrateur des serveurs' : undefined} named onSignOut={() => (location.href = me.cockpit ? `${me.cockpit}?logout=1` : '/')} />;
  const matrix = live?.matrix ?? { name: list?.matrix.name ?? 'ODIN 1', link: list?.matrix.link ?? '', state: 'off' as const };
  const editor = live && editing !== null && (
    <KeyEditor panel={live.panel.number} slot={editing} current={live.keys[editing] ?? null} onClose={() => setEditing(null)} />
  );
  if (narrow) {
    if (!live) return <div className="ic-phone">{list && !panels.length && <Empty icon={LayoutGrid} text="Aucun panel" />}</div>;
    return (
      <>
        <Phone st={live} panels={panels} onPick={pick} canTalk={canTalk} page={Math.min(page, live.pages - 1)} onPage={setPage} edit={edit} onEdit={setEditing} />
        {editor}
      </>
    );
  }
  return (
    <div className="ic">
      <TopBar
        module="Intercom"
        end={
          <>
            <Clock tz={me.timezone} />
            <MatrixPill m={matrix} offline={!online && !!live} audio={live?.audio} />
            {user}
          </>
        }
      >
        <nav className="st-tabs">
          <button type="button" className={tab === 'panel' ? 'on' : ''} onClick={() => setTab('panel')}>
            <LayoutGrid size={15} />
            Panel
          </button>
          <button type="button" className={tab === 'pl' ? 'on' : ''} onClick={() => setTab('pl')}>
            <Activity size={15} />
            Partylines
          </button>
        </nav>
      </TopBar>
      {!live ? (
        <div className="ic-none">{list && !panels.length && <Empty icon={LayoutGrid} text="Aucun panel" />}</div>
      ) : (
        <div className="ic-body">
          <main className="ic-main">
            <div className="ic-ph">
              <div>
                <PanelSwitch st={live} panels={panels} onPick={pick} />
                <p>
                  {live.matrix.name}
                  {live.panel.port > 0 && ` · port ${live.panel.port}`}
                </p>
              </div>
              {me.rights.setup && tab === 'panel' && <EditToggle on={edit} onChange={setEdit} />}
              <div className="ic-sp" />
              {tab === 'panel' && live.pages > 1 && <Pages n={live.pages} page={Math.min(page, live.pages - 1)} onPage={setPage} />}
            </div>
            {tab === 'panel' ? <KeyGrid st={live} page={Math.min(page, live.pages - 1)} canTalk={canTalk} edit={edit} onEdit={setEditing} /> : <Partylines st={live} canTalk={canTalk} />}
          </main>
          <Side st={live} canTalk={canTalk} tz={me.timezone} />
        </div>
      )}
      {editor}
    </div>
  );
}

/** La page « Touches » des réglages du Core : un panel, ses pages, ses touches à régler. */
function KeysPage() {
  const [list] = usePoll<Panels>('/api/panels', 10_000);
  const [panel, pick] = usePanel(list, false);
  const st = useIc((s) => s.state);
  const [page, setPage] = useState(0);
  const [editing, setEditing] = useState<number | null>(null);
  const live: PanelState | null = st && !st.gone && st.panel.number === panel ? st : null;
  const panels = list?.panels ?? [];
  if (list && !panels.length) return <Empty icon={SlidersHorizontal} text="Aucun panel" />;
  return (
    <div className="ic-embed">
      <div className="ic-ph">
        <Dropdown value={String(panel ?? '')} options={panels.map((p) => ({ value: String(p.number), label: `Panel ${String(p.number).padStart(2, '0')}`, note: p.name }))} onChange={(v) => pick(Number(v))} />
        <div className="ic-sp" />
        {live && live.pages > 1 && <Pages n={live.pages} page={page} onPage={setPage} />}
      </div>
      {live && <KeyGrid st={live} page={page} canTalk={false} edit onEdit={setEditing} />}
      {live && editing !== null && <KeyEditor panel={live.panel.number} slot={editing} current={live.keys[editing] ?? null} onClose={() => setEditing(null)} />}
    </div>
  );
}
