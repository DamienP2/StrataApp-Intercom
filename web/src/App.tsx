// La coquille d'Intercom : la barre du haut (le panel au milieu ; heure, matrice, personne), le menu
// à gauche (Panel, Partylines, Réglages), la vue et la colonne de droite au bureau ; le panel seul
// au téléphone. Les pages des réglages (`Setup.tsx`) s'ouvrent dans les onglets du Core ; qui a un
// de leurs droits sans être administrateur (les réglages du Core lui sont fermés) les ouvre ici.
import { useEffect, useState } from 'react';
import type React from 'react';
import { LayoutGrid, Lock, Pencil, Settings, Users } from 'lucide-react';
import { Dropdown, Empty, TopBar, UserMenu, setLang, setTheme, type ThemePref } from '@strata/ui';
import { api } from './api';
import { audio } from './audio';
import { Clock, setServerNow } from './clock';
import { KeyEditor } from './KeyEditor';
import { KeyGrid, KeysEditor, PageTabs } from './Keys';
import { two } from './keylib';
import { LinksPage } from './Links';
import { Partylines } from './Partylines';
import { Phone } from './Phone';
import { MatrixPill } from './Pill';
import { usePoll } from './poll';
import { openPanel, useIc } from './session';
import { KeysPage, LinesPage, MatrixPage, PanelsPage } from './Setup';
import { Side } from './Side';
import type { Me, Panels, Rights, SetupChoices } from './types';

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
  const page = PAGES.find((p) => p.path === location.pathname);
  if (page) return page.may(me.rights) ? <page.View rights={me.rights} /> : <Empty icon={Lock} text="Pas d’accès" />;
  return <Main me={me} />;
}

/** Les pages des réglages, montrées par le Core dans ses onglets, et qui les ouvre. */
const PAGES: { path: string; name: string; may: (r: Rights) => boolean; View: (p: { rights: Rights }) => React.ReactNode }[] = [
  { path: '/matrice', name: 'Matrice', may: (r) => r.routing, View: () => <MatrixPage /> },
  { path: '/panels', name: 'Panels', may: (r) => r.panels, View: () => <PanelsPage /> },
  { path: '/lignes', name: 'Lignes', may: (r) => r.routing || r.lines, View: LinesPage },
  { path: '/touches', name: 'Touches', may: (r) => r.keys || r.keysAll, View: () => <KeysPage /> },
  { path: '/liaisons', name: 'Liaisons', may: (r) => r.routing || r.lines, View: LinksPage },
];

/** Les réglages dans Intercom, en onglets : les mêmes pages que dans le Core. */
function SettingsView({ rights }: { rights: Rights }) {
  const pages = PAGES.filter((p) => p.may(rights));
  const [path, setPath] = useState(pages[0].path);
  const page = pages.find((p) => p.path === path) ?? pages[0];
  return (
    <>
      <div className="ic-bar">
        <div className="ic-tabs" role="tablist">
          {pages.map((p) => (
            <button key={p.path} type="button" role="tab" aria-selected={p === page} className={p === page ? 'on' : ''} onClick={() => setPath(p.path)}>
              {p.name}
            </button>
          ))}
        </div>
      </div>
      <div className="ic-setv">
        <page.View key={page.path} rights={rights} />
      </div>
    </>
  );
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

const titleOf = (p: { number: number; name: string }) => (p.name ? `Panel ${two(p.number)} · ${p.name}` : `Panel ${two(p.number)}`);

function Main({ me }: { me: Me }) {
  const [list] = usePoll<Panels>(me.rights.access ? '/api/panels' : null, 10_000);
  const [panel, pick] = usePanel(list, me.rights.talk);
  const st = useIc((s) => s.state);
  const online = useIc((s) => s.online);
  const narrow = useNarrow();
  const [view, setView] = useState<'panel' | 'pl' | 'set'>('panel');
  const [open, setPage] = useState(0);
  const [want, setEdit] = useState(false);
  const [editing, setEditing] = useState<number | null>(null);
  const canEdit = !!list?.panels.find((p) => p.number === panel)?.edit;
  const edit = want && canEdit;
  const [choices] = usePoll<SetupChoices>(edit ? '/api/setup' : null, 10_000);
  // Le son démarre au premier geste (le navigateur l'exige) ; le micro, pour qui peut parler.
  useEffect(() => {
    const go = () => void audio.start(me.rights.talk);
    document.addEventListener('pointerdown', go, { capture: true });
    return () => document.removeEventListener('pointerdown', go, { capture: true });
  }, [me.rights.talk]);
  useEffect(() => {
    setPage(0);
    setEditing(null);
  }, [panel]);
  const live = st && !st.gone && st.panel.number === panel ? st : null;
  const page = live ? Math.min(open, live.pages - 1) : 0;
  const canTalk = me.rights.talk;
  const panels = list?.panels ?? [];
  const none = !me.rights.access ? <Empty icon={Lock} text="Pas d’accès" /> : list && !panels.length && <Empty icon={LayoutGrid} text="Aucun panel" />;
  const who =
    live && panels.length > 1 ? (
      <Dropdown className="ic-who" value={String(panel)} options={panels.map((p) => ({ value: String(p.number), label: narrow ? p.name || titleOf(p) : titleOf(p) }))} onChange={(v) => pick(Number(v))} />
    ) : (
      live && <b className="ic-who">{narrow ? live.panel.name || titleOf(live.panel) : titleOf(live.panel)}</b>
    );
  if (narrow) return live ? <Phone st={live} title={who} canTalk={canTalk} page={page} onPage={setPage} /> : <div className="ic-phone">{none}</div>;
  const matrix = live?.matrix ?? { name: list?.matrix.name ?? 'ODIN 1', link: list?.matrix.link ?? '', state: 'off' as const };
  const settings = me.user.admin && me.cockpit ? new URL('reglages/applis/intercom', new URL(me.cockpit, location.href)).toString() : null;
  // Ses touches se changent dans la vue Panel ; les réglages, avec un des autres droits.
  const r = me.rights;
  const here = !me.user.admin && r.access && (r.keysAll || r.routing || r.panels || r.lines);
  return (
    <div className="ic">
      <TopBar
        module="Intercom"
        end={
          <>
            <Clock tz={me.timezone} />
            <MatrixPill m={matrix} offline={!online && !!live} audio={live?.audio} />
            <UserMenu name={me.user.display || me.user.name} role={me.user.admin ? 'Administrateur des serveurs' : undefined} named onSignOut={() => (location.href = me.cockpit ? `${me.cockpit}?logout=1` : '/')} />
          </>
        }
      >
        {who}
      </TopBar>
      <div className="ic-shell">
        <nav className="ic-rail">
          <button type="button" className={view === 'panel' ? 'on' : ''} title="Panel" aria-label="Panel" onClick={() => setView('panel')}>
            <LayoutGrid size={19} />
          </button>
          <button type="button" className={view === 'pl' ? 'on' : ''} title="Partylines" aria-label="Partylines" onClick={() => setView('pl')}>
            <Users size={19} />
          </button>
          <span className="ic-sp" />
          {settings && (
            <button type="button" title="Réglages (dans Strata Core)" aria-label="Réglages (dans Strata Core)" onClick={() => (location.href = settings)}>
              <Settings size={18} />
            </button>
          )}
          {here && (
            <button type="button" className={view === 'set' ? 'on' : ''} title="Réglages" aria-label="Réglages" onClick={() => setView('set')}>
              <Settings size={18} />
            </button>
          )}
        </nav>
        <main>
          {view === 'set' ? (
            <SettingsView rights={r} />
          ) : !live ? (
            none
          ) : view === 'pl' ? (
            <Partylines st={live} canTalk={canTalk} />
          ) : (
            <>
              <div className="ic-bar">
                <PageTabs keys={live.keys} pages={live.pages} perPage={live.perPage} page={page} onPage={setPage} edit={edit} />
                <span className="ic-sp" />
                {canEdit && (
                  <button type="button" className={`ic-btn ghost${edit ? ' on' : ''}`} aria-pressed={edit} onClick={() => setEdit(!edit)}>
                    <Pencil size={15} />
                    Modifier
                  </button>
                )}
              </div>
              {edit ? (
                <KeysEditor panel={live.panel.number} keys={live.keys} perPage={live.perPage} page={page} choices={choices} onEdit={setEditing} />
              ) : (
                <KeyGrid st={live} page={page} canTalk={canTalk} />
              )}
            </>
          )}
        </main>
        {live && view !== 'set' && <Side st={live} canTalk={canTalk} tz={me.timezone} />}
      </div>
      {live && editing !== null && <KeyEditor panel={live.panel.number} slot={editing} current={live.keys[editing] ?? null} onClose={() => setEditing(null)} />}
    </div>
  );
}
