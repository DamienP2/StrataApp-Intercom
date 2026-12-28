// Les réglages, montrés par le Core dans ses onglets (et par `App.tsx` à qui n'est pas administrateur) : Matrice (et ses ports), Panels, Lignes
// (partylines et IFB), Touches ; les Liaisons ont leur fichier (`Links.tsx`). Un clic sur une ligne ouvre sa fenêtre ; chaque fenêtre
// s'enregistre seule ; toute suppression se confirme. Ce qu'un port reçoit et envoie se relie dans
// le Core (Routage).
import { useEffect, useState, type MouseEvent, type ReactNode } from 'react';
import { create } from 'zustand';
import { Copy, Headphones, LayoutGrid, Mic, PhoneOff, Plus, RefreshCw, SlidersHorizontal, Smartphone, Trash2, TriangleAlert, User, Users, X } from 'lucide-react';
import { Dropdown, Empty, Field, Modal, Switch, TextInput, confirmDialog, openContextMenu, toast, type DropOption } from '@strata/ui';
import { api } from './api';
import { KeyEditor } from './KeyEditor';
import { KeysEditor, PageTabs } from './Keys';
import { ICONS, attempt, two, type Look } from './keylib';
import { usePoll } from './poll';
import type { Config, IfbDef, KeyDef, LineDef, PanelDef, PortDef, Rights, SetupChoices, Sound } from './types';

/* ---------- Les niveaux ---------- */

interface Levels {
  rx: number[];
  tx: number[];
  pl: number[];
  program: number[];
}
const useLevels = create<Levels>(() => ({ rx: [], tx: [], pl: [], program: [] }));

function useLevelFeed() {
  useEffect(() => {
    let ws: WebSocket | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let gone = false;
    const open = () => {
      ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/config/levels`);
      ws.onmessage = (e) => useLevels.setState(JSON.parse(e.data as string) as Levels);
      ws.onclose = () => {
        useLevels.setState({ rx: [], tx: [], pl: [], program: [] });
        if (!gone) timer = setTimeout(open, 2000);
      };
    };
    open();
    return () => {
      gone = true;
      clearTimeout(timer);
      ws?.close();
    };
  }, []);
}

function Lv({ of, i }: { of: keyof Levels; i: number }) {
  const v = useLevels((s) => s[of][i] ?? 0);
  return (
    <span className="ic-lvs">
      <i style={{ clipPath: `inset(0 ${100 - v}% 0 0)` }} />
    </span>
  );
}

/* ---------- Les morceaux ---------- */

function Flow({ s, ch, of, i }: { s: Sound; ch: number; of: keyof Levels; i: number }) {
  if (!s) return <span className="ic-off">Non relié</span>;
  return (
    <span className="ic-fl">
      <b title={s.label}>{s.label}</b>
      <small title={`Canal ${ch}`}>{ch}</small>
      <Lv of={of} i={i} />
    </span>
  );
}

function Tag({ k, children }: { k: Look; children: ReactNode }) {
  const I = ICONS[k];
  return (
    <span className="ic-tg">
      <I size={12} />
      {children}
    </span>
  );
}

function Act({ title, onClick, children }: { title: string; onClick: (e: MouseEvent) => void; children: ReactNode }) {
  return (
    <button
      type="button"
      title={title}
      aria-label={title}
      onClick={(e) => {
        e.stopPropagation();
        onClick(e);
      }}
    >
      {children}
    </button>
  );
}

function Table({ title, add, onAdd, head, cols, children }: { title: string; add: string; onAdd: () => void; head: string[]; cols?: string; children: ReactNode }) {
  return (
    <div className="ic-card">
      <div className="ic-sh">
        <h2>{title}</h2>
        <span className="ic-sp" />
        <button type="button" className="ic-btn" onClick={onAdd}>
          <Plus size={15} />
          {add}
        </button>
      </div>
      <table className={cols}>
        <thead>
          <tr>
            {head.map((h) => (
              <th key={h}>{h}</th>
            ))}
            <th />
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </div>
  );
}

type What = 'ports' | 'panels' | 'partylines' | 'ifbs';
const url = (what: What, id: string | number) => `/api/config/${what}/${encodeURIComponent(id)}`;

async function remove(what: What, id: string | number, name: string, uses: number, reload: () => void): Promise<boolean> {
  const ok = await confirmDialog({
    title: `Supprimer ${name} ?`,
    message: uses ? `${uses} touche${uses > 1 ? 's' : ''} aussi` : undefined,
    confirm: 'Supprimer',
    danger: true,
  });
  if (!ok || !(await attempt(() => api('DELETE', url(what, id))))) return false;
  reload();
  return true;
}

/** La fenêtre d'une chose des réglages : `id` null, une nouvelle. */
function Editor({ title, what, id, body, ok, onRemove, onClose, reload, children }: { title: string; what: What; id: string | number | null; body: unknown; ok: boolean; onRemove?: () => Promise<boolean>; onClose: () => void; reload: () => void; children: ReactNode }) {
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    const done = await attempt(() => (id === null ? api('POST', `/api/config/${what}`, body) : api('PUT', url(what, id), body)));
    setBusy(false);
    if (!done) return;
    reload();
    onClose();
  };
  return (
    <Modal
      title={title}
      onClose={onClose}
      onSubmit={() => ok && !busy && void save()}
      footer={
        <>
          {onRemove && (
            <button type="button" className="st-btn danger" disabled={busy} onClick={() => void onRemove().then((x) => x && onClose())}>
              Supprimer
            </button>
          )}
          <span className="st-spacer" />
          <button type="button" className="st-btn" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || !ok}>
            Enregistrer
          </button>
        </>
      }
    >
      <div className="ic-form">{children}</div>
    </Modal>
  );
}

/** Un nombre entier dans un champ. */
function Num({ value, onChange }: { value: number; onChange: (n: number) => void }) {
  return <TextInput className="ic-num" inputMode="numeric" value={value ? String(value) : ''} onChange={(v) => onChange(Number(v.replace(/\D/g, '').slice(0, 6)))} />;
}

const portName = (p: { number: number; name: string }) => (p.name ? `${p.number} · ${p.name}` : String(p.number));

function PortPick({ c, value, none, onChange }: { c: Config; value: number; none: string; onChange: (n: number) => void }) {
  return <Dropdown value={String(value)} options={[{ value: '0', label: none }, ...c.ports.map((p) => ({ value: String(p.number), label: portName(p) }))]} onChange={(v) => onChange(Number(v))} />;
}

function PortCell({ c, n, none }: { c: Config; n: number; none: string }) {
  const p = c.ports.find((x) => x.number === n);
  return p ? <>{portName(p)}</> : <span className="ic-off">{none}</span>;
}

/** Le canal d'un son : ceux du flux relié ; sinon, un nombre. */
function Channel({ s, value, onChange }: { s: Sound; value: number; onChange: (n: number) => void }) {
  const n = s?.channels ?? 0;
  if (!n) return <Num value={value} onChange={onChange} />;
  const max = Math.max(n, value);
  return <Dropdown className="ic-ch" value={String(value)} options={Array.from({ length: max }, (_, i) => ({ value: String(i + 1), label: String(i + 1) }))} onChange={(v) => onChange(Number(v))} />;
}

const free = (l: { number: number }[], from: number) => {
  let n = from;
  while (l.some((x) => x.number === n)) n++;
  return n;
};

export function useConfig(): [Config | null, () => void] {
  useLevelFeed();
  return usePoll<Config>('/api/config', 3000);
}

/* ---------- Matrice ---------- */

function PortEditor({ c, p, ...rest }: { c: Config; p: PortDef | null; onClose: () => void; reload: () => void }) {
  const [v, set] = useState<PortDef>(p ?? { number: free(c.ports, Math.max(100, ...c.ports.map((x) => x.number)) + 1), name: '', rx: null, rxCh: 1, tx: null, txCh: 1, uses: 0 });
  return (
    <Editor title={p ? `Port ${p.number}` : 'Port'} what="ports" id={p?.number ?? null} body={{ number: v.number, name: v.name, rxCh: v.rxCh || 1, txCh: v.txCh || 1 }} ok={v.number > 0} onRemove={p ? () => remove('ports', p.number, `le port ${p.number}`, p.uses, rest.reload) : undefined} {...rest}>
      <Field label="Numéro">
        <Num value={v.number} onChange={(number) => set({ ...v, number })} />
      </Field>
      <Field label="Nom">
        <TextInput value={v.name} maxLength={40} onChange={(name) => set({ ...v, name })} />
      </Field>
      <Field label="Canal reçu" group>
        <Channel s={v.rx} value={v.rxCh} onChange={(rxCh) => set({ ...v, rxCh })} />
      </Field>
      <Field label="Canal envoyé" group>
        <Channel s={v.tx} value={v.txCh} onChange={(txCh) => set({ ...v, txCh })} />
      </Field>
    </Editor>
  );
}

export function MatrixPage() {
  const [c, reload] = useConfig();
  const [edit, setEdit] = useState<PortDef | 'new' | null>(null);
  if (!c) return null;
  const save = (x: Partial<Pick<Config, 'matrix' | 'link' | 'vox'>>) => void attempt(() => api('PUT', '/api/config/matrix', { matrix: c.matrix, link: c.link, vox: c.vox, ...x })).then(reload);
  const vox = (v: string) => {
    const n = Number(v.trim().replace(',', '.').replace('−', '-'));
    if (v.trim() && Number.isFinite(n)) save({ vox: n });
    else reload();
  };
  return (
    <div className="ic-set">
      <div className="ic-card ic-flds">
        <label>
          Nom
          <TextInput value={c.matrix} commitOnBlur onChange={(matrix) => save({ matrix })} />
        </label>
        <label>
          Lien
          <TextInput value={c.link} commitOnBlur onChange={(link) => save({ link })} />
        </label>
        <label>
          Seuil d’appel
          <span className="ic-un">
            <TextInput value={String(c.vox)} commitOnBlur onChange={vox} />
            <i>dBFS</i>
          </span>
        </label>
      </div>
      <Table title="Ports" add="Port" onAdd={() => setEdit('new')} head={['Port', 'Nom', 'Reçu', 'Envoyé', 'Utilisé par']}>
        {c.ports.map((p, i) => (
          <tr key={p.number} onClick={() => setEdit(p)}>
            <td className="n">{p.number}</td>
            <td>
              <b>{p.name}</b>
            </td>
            <td>
              <Flow s={p.rx} ch={p.rxCh} of="rx" i={i} />
            </td>
            <td>
              <Flow s={p.tx} ch={p.txCh} of="tx" i={i} />
            </td>
            <td>
              <span className="ic-tgs">
                {c.panels.filter((x) => x.port === p.number).map((x) => (
                  <Tag key={x.number} k="panel">
                    Panel {two(x.number)}
                  </Tag>
                ))}
                {c.partylines.filter((x) => x.port === p.number).map((x) => (
                  <Tag key={x.alias} k="pl">
                    {x.alias}
                  </Tag>
                ))}
                {c.ifbs.filter((x) => x.port === p.number).map((x) => (
                  <Tag key={x.alias} k="ifb">
                    {x.alias}
                  </Tag>
                ))}
              </span>
            </td>
            <td>
              <span className="ic-acts">
                <Act title="Supprimer" onClick={() => void remove('ports', p.number, `le port ${p.number}`, p.uses, reload)}>
                  <Trash2 size={15} />
                </Act>
              </span>
            </td>
          </tr>
        ))}
      </Table>
      {edit && <PortEditor c={c} p={edit === 'new' ? null : edit} onClose={() => setEdit(null)} reload={reload} />}
    </div>
  );
}

/* ---------- Panels ---------- */

type Whom = 'all' | 'user' | 'group';
const people = (l: { id: string; name: string }[], id: string): DropOption[] => [...l.map((x) => ({ value: x.id, label: x.name })), ...(id && !l.some((x) => x.id === id) ? [{ value: id, label: id }] : [])];

function PanelEditor({ c, p, ...rest }: { c: Config; p: PanelDef | null; onClose: () => void; reload: () => void }) {
  const [v, set] = useState<PanelDef>(p ?? { number: free(c.panels, 1), name: '', port: 0, user: '', group: '', remote: null, away: null, keys: 0, edit: false, open: [], uses: 0 });
  const [whom, setWhom] = useState<Whom>(v.user ? 'user' : v.group ? 'group' : 'all');
  const [away, setAway] = useState(!!p?.remote);
  const body = { away, number: v.number, name: v.name, port: v.port, user: whom === 'user' ? v.user : '', group: whom === 'group' ? v.group : '' };
  const ok = v.number > 0 && (whom === 'all' || !!(whom === 'user' ? v.user : v.group));
  return (
    <Editor title={p ? `Panel ${two(p.number)}` : 'Panel'} what="panels" id={p?.number ?? null} body={body} ok={ok} onRemove={p ? () => remove('panels', p.number, `le panel ${two(p.number)}`, p.keys + p.uses, rest.reload) : undefined} {...rest}>
      <Field label="Numéro">
        <Num value={v.number} onChange={(number) => set({ ...v, number })} />
      </Field>
      <Field label="Nom">
        <TextInput value={v.name} maxLength={40} onChange={(name) => set({ ...v, name })} />
      </Field>
      <Field label="Port" group>
        <PortPick c={c} value={v.port} none="Aucun" onChange={(port) => set({ ...v, port })} />
      </Field>
      <Field label="Pour" group>
        <div className="ic-whom">
          <div className="st-segmented">
            {(['all', 'user', 'group'] as Whom[]).map((w) => (
              <button key={w} type="button" className={whom === w ? 'on' : ''} onClick={() => setWhom(w)}>
                {{ all: 'Tous', user: 'Personne', group: 'Groupe' }[w]}
              </button>
            ))}
          </div>
          {whom === 'user' && <Dropdown value={v.user} placeholder="—" options={people(c.users, v.user)} onChange={(user) => set({ ...v, user })} />}
          {whom === 'group' && <Dropdown value={v.group} placeholder="—" options={people(c.groups, v.group)} onChange={(group) => set({ ...v, group })} />}
        </div>
      </Field>
      <Field label="À distance" group>
        <Switch checked={away} onChange={setAway} />
      </Field>
      {away && <Remote c={c} p={p} reload={rest.reload} />}
    </Editor>
  );
}

/** Son adresse de dehors : la même tant qu'on n'en demande pas une autre. */
function Remote({ c, p, reload }: { c: Config; p: PanelDef | null; reload: () => void }) {
  const renew = async () => {
    const ok = await confirmDialog({ title: 'Changer l’adresse ?', message: 'L’ancienne ne marchera plus.', confirm: 'Changer', danger: true });
    if (ok && (await attempt(() => api('POST', `/api/panels/${p?.number}/remote/renew`)))) reload();
  };
  return (
    <>
      {p?.remote && (
        <div className="ic-url">
          <code>{remoteUrl(c, p.remote).replace(/^https?:\/\//, '')}</code>
          <button type="button" className="ic-x" title="Copier" aria-label="Copier" onClick={() => void copyUrl(remoteUrl(c, p.remote!))}>
            <Copy size={14} />
          </button>
          <button type="button" className="ic-x" title="Changer l’adresse" aria-label="Changer l’adresse" onClick={() => void renew()}>
            <RefreshCw size={14} />
          </button>
        </div>
      )}
      {!c.gate?.connected && (
        <p className="ic-warn">
          <TriangleAlert size={14} />
          {c.gate ? 'Gate n’est pas relié' : 'Sans Strata Gate, sur le réseau local seulement'}
        </p>
      )}
    </>
  );
}

const remoteUrl = (c: Config, path: string) => (c.gate?.url ?? location.origin).replace(/\/$/, '') + path;

async function copyUrl(url: string) {
  try {
    await navigator.clipboard.writeText(url);
    toast('Adresse copiée');
  } catch {
    toast('Copie refusée par le navigateur', 'error');
  }
}

function Pour({ c, p }: { c: Config; p: PanelDef }) {
  const I = p.user ? User : Users;
  const name = p.user ? c.users.find((x) => x.id === p.user)?.name ?? p.user : p.group ? c.groups.find((x) => x.id === p.group)?.name ?? p.group : 'Tous';
  return (
    <span className="ic-tg">
      <I size={12} />
      {name}
    </span>
  );
}

export function PanelsPage() {
  const [c, reload] = useConfig();
  const [edit, setEdit] = useState<number | 'new' | null>(null);
  const [keys, setKeys] = useState<number | null>(null);
  if (!c) return null;
  if (keys !== null) return <KeysPage only={keys} onBack={() => (setKeys(null), reload())} />;
  const now = typeof edit === 'number' ? c.panels.find((p) => p.number === edit) : null;
  const cut = async (p: PanelDef) => {
    const ok = await confirmDialog({ title: `Couper ${p.name || `le panel ${two(p.number)}`} ?`, message: 'Seulement la personne à distance.', confirm: 'Couper', danger: true });
    if (ok && (await attempt(() => api('POST', `/api/panels/${p.number}/remote/cut`)))) reload();
  };
  const duplicate = async (n: number) => {
    let to = 0;
    if (!(await attempt(async () => (to = (await api<{ number: number }>('POST', `/api/config/panels/${n}/duplicate`)).number)))) return;
    reload();
    setEdit(to);
  };
  return (
    <div className="ic-set">
      <Table title="Panels" add="Panel" onAdd={() => setEdit('new')} head={['N°', 'Nom', 'Port', 'Pour', 'Touches', 'Ouvert par']}>
        {c.panels.map((p) => (
          <tr key={p.number} onClick={() => setEdit(p.number)}>
            <td className="n">{two(p.number)}</td>
            <td>
              <b>{p.name}</b>
            </td>
            <td>
              <PortCell c={c} n={p.port} none="Aucun" />
            </td>
            <td>
              <Pour c={c} p={p} />
            </td>
            <td className="n">{p.keys}</td>
            <td>
              {p.open.length > 0 && (
                <span className="ic-by">
                  <i />
                  {p.open.join(', ')}
                </span>
              )}
            </td>
            <td>
              <span className="ic-acts">
                {p.away !== null && (
                  <Act title="Couper à distance" onClick={() => void cut(p)}>
                    <PhoneOff size={15} />
                  </Act>
                )}
                {p.remote && (
                  <Act title="Copier l’adresse à distance" onClick={() => void copyUrl(remoteUrl(c, p.remote!))}>
                    <Smartphone size={15} />
                  </Act>
                )}
                {p.edit && (
                  <Act title="Touches" onClick={() => setKeys(p.number)}>
                    <LayoutGrid size={15} />
                  </Act>
                )}
                <Act title="Dupliquer" onClick={() => void duplicate(p.number)}>
                  <Copy size={15} />
                </Act>
                <Act title="Supprimer" onClick={() => void remove('panels', p.number, `le panel ${two(p.number)}`, p.keys + p.uses, reload)}>
                  <Trash2 size={15} />
                </Act>
              </span>
            </td>
          </tr>
        ))}
      </Table>
      {edit === 'new' && <PanelEditor c={c} p={null} onClose={() => setEdit(null)} reload={reload} />}
      {now && <PanelEditor key={now.number} c={c} p={now} onClose={() => setEdit(null)} reload={reload} />}
    </div>
  );
}

/* ---------- Lignes ---------- */

export function LineEditor({ c, l, ...rest }: { c: Config; l: LineDef | null; onClose: () => void; reload: () => void }) {
  const [v, set] = useState<LineDef>(l ?? { alias: '', name: '', port: 0, uses: 0 });
  return (
    <Editor title={l?.alias ?? 'Partyline'} what="partylines" id={l?.alias ?? null} body={{ alias: v.alias, name: v.name, port: v.port }} ok={!!v.alias.trim()} onRemove={l ? () => remove('partylines', l.alias, l.alias, l.uses, rest.reload) : undefined} {...rest}>
      <Field label="Alias">
        <TextInput value={v.alias} maxLength={10} onChange={(alias) => set({ ...v, alias })} />
      </Field>
      <Field label="Nom">
        <TextInput value={v.name} maxLength={40} onChange={(name) => set({ ...v, name })} />
      </Field>
      <Field label="Port" group>
        <PortPick c={c} value={v.port} none="Strata seulement" onChange={(port) => set({ ...v, port })} />
      </Field>
    </Editor>
  );
}

/** La baisse du programme quand on parle, en dB ; -60 : coupé. */
export const dimName = (d: number) => (d <= -60 ? 'Coupé' : d >= 0 ? 'Aucune' : `−${Math.abs(d)} dB`);

/** Des panels en pastilles : × enlève (sauf ceux qu'une touche de groupe donne), + en ajoute. */
function Chips({ c, look, value, kept, onChange }: { c: Config; look: 'talk' | 'listen'; value: number[]; kept: (n: number) => string | null; onChange: (l: number[]) => void }) {
  const I = look === 'talk' ? Mic : Headphones;
  const label = (p: PanelDef) => p.name || `Panel ${two(p.number)}`;
  const rest = c.panels.filter((p) => !value.includes(p.number));
  return (
    <div className="ic-chips">
      {c.panels
        .filter((p) => value.includes(p.number))
        .map((p) => {
          const by = kept(p.number);
          return (
            <span key={p.number} className={look} title={by ? `Touche de groupe ${by}` : undefined}>
              <I size={12} />
              {label(p)}
              {!by && (
                <button type="button" aria-label={`Enlever ${label(p)}`} onClick={() => onChange(value.filter((n) => n !== p.number))}>
                  <X size={12} />
                </button>
              )}
            </span>
          );
        })}
      {rest.length > 0 && (
        <button type="button" className="add" aria-label="Ajouter" onClick={(e) => openContextMenu(e, rest.map((p) => ({ label: label(p), onClick: () => onChange([...value, p.number]) })))}>
          <Plus size={13} />
        </button>
      )}
    </div>
  );
}

export function IfbEditor({ c, l, ...rest }: { c: Config; l: IfbDef | null; onClose: () => void; reload: () => void }) {
  const [v, set] = useState<IfbDef>(l ?? { alias: '', name: '', port: 0, uses: 0, program: null, programCh: 1, dim: -20 });
  const mine = c.links.filter((x) => l && x.target === `ifb:${l.alias}`);
  const [talkers, setTalkers] = useState(mine.filter((x) => x.talk).map((x) => x.panel));
  const [listeners, setListeners] = useState(mine.filter((x) => x.listen).map((x) => x.panel));
  const by = (n: number) => mine.find((x) => x.panel === n);
  return (
    <Editor title={l?.alias ?? 'IFB'} what="ifbs" id={l?.alias ?? null} body={{ alias: v.alias, name: v.name, programCh: v.programCh || 1, port: v.port, dim: v.dim, talkers, listeners }} ok={!!v.alias.trim()} onRemove={l ? () => remove('ifbs', l.alias, l.alias, l.uses, rest.reload) : undefined} {...rest}>
      <Field label="Alias">
        <TextInput value={v.alias} maxLength={10} onChange={(alias) => set({ ...v, alias })} />
      </Field>
      <Field label="Nom">
        <TextInput value={v.name} maxLength={40} onChange={(name) => set({ ...v, name })} />
      </Field>
      <Field label="Programme" group>
        <div className="ic-ro">
          {v.program ? <b>{v.program.label}</b> : <span className="ic-off">Non relié</span>}
          <small>canal</small>
          <Channel s={v.program} value={v.programCh} onChange={(programCh) => set({ ...v, programCh })} />
        </div>
      </Field>
      <Field label="Baisse" group>
        <div className="ic-ro">
          <input type="range" className="ic-fd" aria-label="Baisse" min={-60} max={0} value={v.dim} style={{ ['--v' as string]: `${((v.dim + 60) / 60) * 100}%` }} onChange={(e) => set({ ...v, dim: Number(e.target.value) })} />
          <b className="db">{dimName(v.dim)}</b>
        </div>
      </Field>
      <Field label="Oreillette" group>
        <PortPick c={c} value={v.port} none="Aucune" onChange={(port) => set({ ...v, port })} />
      </Field>
      <Field label="Interrompent" group>
        <Chips c={c} look="talk" value={talkers} kept={(n) => by(n)?.groupTalk ?? null} onChange={setTalkers} />
      </Field>
      <Field label="Écoutent" group>
        <Chips c={c} look="listen" value={listeners} kept={(n) => by(n)?.groupListen ?? null} onChange={setListeners} />
      </Field>
    </Editor>
  );
}

/** Les partylines et les IFB : ce que la personne a le droit de changer. */
export function LinesPage({ rights }: { rights: Rights }) {
  const [c, reload] = useConfig();
  const [line, setLine] = useState<LineDef | 'new' | null>(null);
  const [ifb, setIfb] = useState<IfbDef | 'new' | null>(null);
  if (!c) return null;
  return (
    <div className="ic-set">
      {rights.lines && (
        <Table title="Partylines" add="Partyline" onAdd={() => setLine('new')} head={['Alias', 'Nom', 'Port', 'Niveau']} cols="fx">
          {c.partylines.map((l, i) => (
            <tr key={l.alias} onClick={() => setLine(l)}>
              <td>
                <b>{l.alias}</b>
              </td>
              <td>{l.name}</td>
              <td>
                <PortCell c={c} n={l.port} none="Strata seulement" />
              </td>
              <td>
                <Lv of="pl" i={i} />
              </td>
              <td>
                <span className="ic-acts">
                  <Act title="Supprimer" onClick={() => void remove('partylines', l.alias, l.alias, l.uses, reload)}>
                    <Trash2 size={15} />
                  </Act>
                </span>
              </td>
            </tr>
          ))}
        </Table>
      )}
      {rights.routing && (
        <Table title="IFB" add="IFB" onAdd={() => setIfb('new')} head={['Alias', 'Nom', 'Programme', 'Oreillette', 'Baisse']} cols="fx six">
          {c.ifbs.map((l, i) => (
            <tr key={l.alias} onClick={() => setIfb(l)}>
              <td>
                <b>{l.alias}</b>
              </td>
              <td>{l.name}</td>
              <td>
                <Flow s={l.program} ch={l.programCh} of="program" i={i} />
              </td>
              <td>
                <PortCell c={c} n={l.port} none="Aucune" />
              </td>
              <td className="n">{dimName(l.dim)}</td>
              <td>
                <span className="ic-acts">
                  <Act title="Supprimer" onClick={() => void remove('ifbs', l.alias, l.alias, l.uses, reload)}>
                    <Trash2 size={15} />
                  </Act>
                </span>
              </td>
            </tr>
          ))}
        </Table>
      )}
      {line && <LineEditor c={c} l={line === 'new' ? null : line} onClose={() => setLine(null)} reload={reload} />}
      {ifb && <IfbEditor c={c} l={ifb === 'new' ? null : ifb} onClose={() => setIfb(null)} reload={reload} />}
    </div>
  );
}

/* ---------- Touches ---------- */

/** Les touches d'un panel ; `only` : celui-là, ouvert depuis la liste des panels. */
export function KeysPage({ only, onBack }: { only?: number; onBack?: () => void }) {
  const [choices] = usePoll<SetupChoices>('/api/setup', 10_000);
  const [want, setWant] = useState<number | null>(only ?? null);
  const panels = (choices?.panels ?? []).filter((p) => p.edit).sort((a, b) => a.number - b.number);
  const panel = panels.some((p) => p.number === want) ? want : panels[0]?.number ?? null;
  const [got, reload] = usePoll<{ keys: (KeyDef | null)[] }>(panel === null ? null : `/api/panels/${panel}/keys`, 3000);
  const [page, setPage] = useState(0);
  const [editing, setEditing] = useState<number | null>(null);
  if (choices && !panels.length) return <Empty icon={SlidersHorizontal} text="Aucun panel" />;
  if (!choices || !got || panel === null) return null;
  const copyTo = async (to: { number: number; name: string }) => {
    const ok = await confirmDialog({ title: `Remplacer les touches du panel ${two(to.number)} ?`, message: to.name || undefined, confirm: 'Copier' });
    if (ok) await attempt(() => api('POST', `/api/panels/${panel}/copy`, { to: to.number }));
  };
  const others = panels.filter((p) => p.number !== panel);
  return (
    <div className="ic-set keys">
      <div className="ic-bar">
        {onBack && (
          <button type="button" className="ic-btn" onClick={onBack}>
            Retour
          </button>
        )}
        <Dropdown className="ic-panels" value={String(panel)} options={panels.map((p) => ({ value: String(p.number), label: p.name ? `Panel ${two(p.number)} · ${p.name}` : `Panel ${two(p.number)}` }))} onChange={(v) => setWant(Number(v))} />
        <PageTabs keys={got.keys} pages={choices.pages} perPage={choices.perPage} page={page} onPage={setPage} edit />
        <span className="ic-sp" />
        {others.length > 0 && (
          <button type="button" className="ic-btn" onClick={(e) => openContextMenu(e, others.map((p) => ({ label: p.name ? `Panel ${two(p.number)} · ${p.name}` : `Panel ${two(p.number)}`, onClick: () => void copyTo(p) })))}>
            <Copy size={15} />
            Copier vers…
          </button>
        )}
      </div>
      <KeysEditor key={panel} panel={panel} keys={got.keys} perPage={choices.perPage} page={page} choices={choices} onEdit={setEditing} onDone={reload} />
      {editing !== null && <KeyEditor panel={panel} slot={editing} current={got.keys[editing] ?? null} onClose={() => setEditing(null)} onDone={reload} />}
    </div>
  );
}
