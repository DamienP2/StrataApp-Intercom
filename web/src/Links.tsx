// Les liaisons (réglages) : qui parle à quoi, qui écoute quoi. En liens — les IFB ou les partylines
// au milieu, ce qui y parle à gauche, ce qui l'écoute à droite — ou en matrice, chaque panel face à
// tout ce qu'il peut joindre. Une liaison, c'est une touche du panel et ses droits. Le programme
// d'un IFB se relie dans le Core (Routage).
import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type PointerEvent as RPointer } from 'react';
import { Ear, Grid3x3, Headphones, Mic, Plug, Plus, SlidersHorizontal, Users, Waypoints, type LucideIcon } from 'lucide-react';
import { Empty, openContextMenu, toast } from '@strata/ui';
import { api } from './api';
import { attempt, two } from './keylib';
import { IfbEditor, LineEditor, dimName, useConfig } from './Setup';
import type { Config, IfbDef, LineDef, LinkDef, Rights } from './types';

type Kind = 'ifb' | 'pl';
type Look = 'talk' | 'listen' | 'prog';
interface Wire {
  /** Le point de gauche, celui de droite. */
  a: string;
  b: string;
  c: Look;
}

const nameOf = (p: { number: number; name: string }) => p.name || `Panel ${two(p.number)}`;
const portOf = (p: { number: number; name: string }) => p.name || `Port ${p.number}`;
const NONE = { talk: false, listen: false, groupTalk: null, groupListen: null };

export const linkOf = (c: Config, panel: number, target: string): Pick<LinkDef, 'talk' | 'listen' | 'groupTalk' | 'groupListen'> => c.links.find((l) => l.panel === panel && l.target === target) ?? NONE;

/** Règle parler ou écouter d'un panel vers une cible ; ce que donne une touche de groupe reste. */
async function setLink(c: Config, panel: number, target: string, x: { talk?: boolean; listen?: boolean }): Promise<boolean> {
  const l = linkOf(c, panel, target);
  const by = x.talk === false ? l.groupTalk : x.listen === false ? l.groupListen : null;
  if (by) {
    toast(`Donné par la touche de groupe ${by}`, 'error');
    return false;
  }
  return attempt(() => api('PUT', '/api/config/link', { panel, target, talk: x.talk ?? l.talk, listen: x.listen ?? l.listen }));
}

function Foot({ kind, setKind, c }: { kind?: Kind; setKind?: (k: Kind) => void; c: Config }) {
  return (
    <footer className="ic-lkf">
      <span className="ic-lgd">
        {kind === 'ifb' && (
          <span>
            <i className="prog" />
            Programme
          </span>
        )}
        <span>
          <i className="talk" />
          Parle
        </span>
        <span>
          <i className="listen" />
          Écoute
        </span>
      </span>
      <span className="ic-sp" />
      {setKind && (
        <div className="ic-tabs" role="tablist">
          {(
            [
              ['ifb', 'IFB', c.ifbs.length],
              ['pl', 'Partylines', c.partylines.length],
            ] as [Kind, string, number][]
          ).map(([k, n, count]) => (
            <button key={k} type="button" role="tab" aria-selected={kind === k} className={kind === k ? 'on' : ''} onClick={() => setKind(k)}>
              {n}
              <small>{count}</small>
            </button>
          ))}
        </div>
      )}
    </footer>
  );
}

/* ---------- Les liens ---------- */

interface Row {
  id: string;
  name: string;
  sub: string;
  I: LucideIcon;
}

function wires(c: Config, kind: Kind): Wire[] {
  const lines: LineDef[] = kind === 'ifb' ? c.ifbs : c.partylines;
  const out: Wire[] = [];
  for (const l of lines) {
    const target = `${kind}:${l.alias}`;
    for (const x of c.links.filter((x) => x.target === target)) {
      if (x.talk) out.push({ a: `t:panel:${x.panel}`, b: `in:${l.alias}`, c: 'talk' });
      if (x.listen) out.push({ a: `out:${l.alias}`, b: `h:panel:${x.panel}`, c: 'listen' });
    }
    if (l.port) {
      if (kind === 'pl') out.push({ a: `t:port:${l.port}`, b: `in:${l.alias}`, c: 'talk' });
      out.push({ a: `out:${l.alias}`, b: `h:port:${l.port}`, c: 'listen' });
    }
    const program = (l as IfbDef).program;
    if (kind === 'ifb' && program) out.push({ a: `s:${program.key}`, b: `prog:${l.alias}`, c: 'prog' });
  }
  return out;
}

/** Deux points qui se relient : [celui de la carte, celui du bord], ou null. */
function pair(x: string, y: string): [string, string] | null {
  const [a, b] = /^(in|out):/.test(x) ? [x, y] : [y, x];
  return (a.startsWith('in:') && b.startsWith('t:')) || (a.startsWith('out:') && b.startsWith('h:')) ? [a, b] : null;
}

const curve = (x: number, y: number, X: number, Y: number) => {
  const m = Math.max(30, Math.abs(X - x) / 2);
  return `M${x},${y} C${x + m},${y} ${X - m},${Y} ${X},${Y}`;
};

/** `ro` : à voir seulement. */
function LinksView({ c, kind, ro, reload, onEdit }: { c: Config; kind: Kind; ro: boolean; reload: () => void; onEdit: (l: LineDef) => void }) {
  const board = useRef<HTMLDivElement>(null);
  const [geo, setGeo] = useState<{ w: number; h: number; at: Record<string, [number, number]> }>({ w: 0, h: 0, at: {} });
  const [armed, setArmed] = useState<string | null>(null);
  const [drag, setDrag] = useState<{ id: string; x: number; y: number } | null>(null);
  const moved = useRef(false);
  const all = wires(c, kind);
  const lines: LineDef[] = kind === 'ifb' ? c.ifbs : c.partylines;

  const measure = () => {
    const el = board.current;
    if (!el) return;
    const b = el.getBoundingClientRect();
    const at: Record<string, [number, number]> = {};
    el.querySelectorAll<HTMLElement>('[data-p]').forEach((p) => {
      const r = p.getBoundingClientRect();
      at[p.dataset.p!] = [r.left + r.width / 2 - b.left, r.top + r.height / 2 - b.top];
    });
    setGeo((g) => {
      const n = { w: b.width, h: b.height, at };
      return JSON.stringify(n) === JSON.stringify(g) ? g : n;
    });
  };
  useLayoutEffect(measure);
  useEffect(() => {
    const o = new ResizeObserver(measure);
    if (board.current) o.observe(board.current);
    void document.fonts.ready.then(measure);
    return () => o.disconnect();
  }, []);
  useEffect(() => setArmed(null), [kind]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setArmed(null);
    addEventListener('keydown', esc);
    return () => removeEventListener('keydown', esc);
  }, []);

  /** Relie (ou délie) deux points. */
  const join = async (x: string, y: string, on: boolean) => {
    const p = pair(x, y);
    if (!p) return;
    const alias = p[0].slice(p[0].indexOf(':') + 1);
    const talk = p[0].startsWith('in:');
    const [, what, n] = p[1].split(':');
    const l = lines.find((l) => l.alias === alias);
    if (!l) return;
    let ok: boolean;
    if (what === 'panel') ok = await setLink(c, Number(n), `${kind}:${alias}`, talk ? { talk: on } : { listen: on });
    else {
      const body = { alias: l.alias, name: l.name, port: on ? Number(n) : 0, ...(kind === 'ifb' && { programCh: (l as IfbDef).programCh, dim: (l as IfbDef).dim }) };
      ok = await attempt(() => api('PUT', `/api/config/${kind === 'ifb' ? 'ifbs' : 'partylines'}/${encodeURIComponent(l.alias)}`, body));
    }
    if (ok) reload();
  };

  const linked = (x: string, y: string) => all.some((w) => (w.a === x && w.b === y) || (w.a === y && w.b === x));
  const from = drag?.id ?? armed;
  const can = (id: string) => !!from && !!pair(from, id);
  const click = (id: string) => {
    if (moved.current) return;
    if (armed && armed !== id && pair(armed, id)) {
      const on = !linked(armed, id);
      setArmed(null);
      void join(armed, id, on);
    } else setArmed(armed === id ? null : id);
  };
  const down = (id: string) => (e: RPointer) => {
    if (e.button !== 0) return;
    moved.current = false;
    if (id.startsWith('s:') || id.startsWith('prog:')) return;
    const [x0, y0] = [e.clientX, e.clientY];
    const move = (m: PointerEvent) => {
      if (!moved.current && Math.hypot(m.clientX - x0, m.clientY - y0) < 5) return;
      moved.current = true;
      const b = board.current!.getBoundingClientRect();
      setDrag({ id, x: m.clientX - b.left, y: m.clientY - b.top });
    };
    const end = (m: PointerEvent) => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', end);
      removeEventListener('pointercancel', end);
      setDrag(null);
      if (!moved.current || m.type === 'pointercancel') return;
      setArmed(null);
      const to = document.elementFromPoint(m.clientX, m.clientY)?.closest<HTMLElement>('[data-row]')?.dataset.row;
      if (to && pair(id, to) && !linked(id, to)) void join(id, to, true);
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', end);
    addEventListener('pointercancel', end);
  };

  const dot = (id: string) => <i className={`ic-lp ${all.find((w) => w.a === id || w.b === id)?.c ?? ''}`} data-p={id} />;
  const cls = (id: string) => [armed === id && 'on', from && from !== id && (can(id) ? 'can' : 'no')].filter(Boolean).join(' ');
  const act = (id: string) => (ro ? { 'data-row': id } : { 'data-row': id, onClick: () => click(id), onPointerDown: down(id) });
  const row = (r: Row, right?: boolean) => (
    <button type="button" key={r.id} className={`ic-lr${right ? ' r' : ''} ${cls(r.id)}`} aria-pressed={armed === r.id} {...act(r.id)}>
      {right && dot(r.id)}
      <r.I size={14} />
      <b>{r.name}</b>
      <small>{r.sub}</small>
      {!right && dot(r.id)}
    </button>
  );
  const end = (id: string, label: string, right?: boolean) => (
    <button type="button" className={`ic-lio${right ? ' r' : ''} ${cls(id)}`} aria-pressed={armed === id} {...act(id)}>
      {!right && dot(id)}
      {label}
      {right && dot(id)}
    </button>
  );

  // Les ports d'un panel ou d'une ligne de l'autre sorte n'ont rien à faire ici.
  const taken = new Set([...c.panels, ...(kind === 'ifb' ? c.partylines : c.ifbs)].map((x) => x.port));
  const own = new Set(lines.map((l) => l.port));
  const ports = c.ports.filter((p) => own.has(p.number) || !taken.has(p.number));
  // Un IFB montre à part les ports qui lui servent déjà d'oreillette.
  const ears = kind === 'ifb' ? ports.filter((p) => own.has(p.number)) : [];
  const others = ports.filter((p) => !ears.includes(p));
  const programs = [...new Map(c.ifbs.flatMap((l) => (l.program ? [[l.program.key, l.program] as const] : []))).values()];
  const panels = (side: string, I: LucideIcon): Row[] => c.panels.map((p) => ({ id: `${side}:panel:${p.number}`, name: nameOf(p), sub: two(p.number), I }));
  const plugs = (side: string, I: LucideIcon, l = ports): Row[] => l.map((p) => ({ id: `${side}:port:${p.number}`, name: portOf(p), sub: String(p.number), I }));

  const path = (w: Wire) => {
    const [a, b] = [geo.at[w.a], geo.at[w.b]];
    return a && b ? curve(a[0], a[1], b[0], b[1]) : null;
  };
  const start = drag && geo.at[drag.id];
  const outward = drag && /^(t|out):/.test(drag.id);
  const menu = (e: MouseEvent, w: Wire) => openContextMenu(e, [{ label: 'Retirer le lien', danger: true, onClick: () => void join(w.a, w.b, false) }]);
  return (
    <div className="ic-lkb">
      <div className={`ic-lks${drag ? ' drag' : ''}`} ref={board} onClick={(e) => e.target === e.currentTarget && setArmed(null)}>
        <section className="ic-lc">
          <h3>Parlent</h3>
          {panels('t', Mic).map((r) => row(r))}
          {kind === 'ifb' ? (
            programs.length > 0 && (
              <>
                <h4>Programmes</h4>
                {programs.map((p) => row({ id: `s:${p.key}`, name: p.label, sub: p.from, I: Headphones }))}
              </>
            )
          ) : (
            <>
              <h4>Ports</h4>
              {plugs('t', Plug).map((r) => row(r))}
            </>
          )}
        </section>
        <div className="ic-lm">
          {lines.map((l) => (
            <section className="ic-lcard" key={l.alias}>
              <header>
                <button type="button" disabled={ro} onClick={() => onEdit(l)}>
                  {kind === 'ifb' ? <Ear size={15} /> : <Users size={15} />}
                  <b>{l.alias}</b>
                  <span>{l.name}</span>
                </button>
              </header>
              {kind === 'ifb' && (
                <div className="ic-lrow" title="Se relie dans le Routage">
                  {dot(`prog:${l.alias}`)}
                  Programme
                  <small>{dimName((l as IfbDef).dim)}</small>
                </div>
              )}
              <div className="ic-lrow two">
                {end(`in:${l.alias}`, kind === 'ifb' ? 'Interrompent' : 'Parlent')}
                {end(`out:${l.alias}`, kind === 'ifb' ? 'Oreillette' : 'Écoutent', true)}
              </div>
            </section>
          ))}
        </div>
        <section className="ic-lc">
          <h3>Écoutent</h3>
          {kind === 'ifb' && (
            <>
              {ears.length > 0 && <h4 className="first">Oreillettes</h4>}
              {plugs('h', Ear, ears).map((r) => row(r, true))}
              <h4 className={ears.length ? '' : 'first'}>Panels</h4>
            </>
          )}
          {panels('h', Headphones).map((r) => row(r, true))}
          {others.length > 0 && <h4>Ports</h4>}
          {plugs('h', Plug, others).map((r) => row(r, true))}
        </section>
        <svg className="ic-ls" viewBox={`0 0 ${geo.w || 1} ${geo.h || 1}`}>
          {all.map((w) => {
            const d = path(w);
            const hi = armed && (w.a === armed || w.b === armed);
            return (
              d && (
                <g key={`${w.a}>${w.b}`} className={`${w.c}${hi ? ' hi' : armed ? ' dim' : ''}`} data-link={`${w.a}>${w.b}`}>
                  <path d={d} />
                  {w.c !== 'prog' && !ro && <path className="hit" d={d} onClick={(e) => menu(e, w)} />}
                </g>
              )
            );
          })}
          {drag && start && <path className="tmp" d={outward ? curve(start[0], start[1], drag.x, drag.y) : curve(drag.x, drag.y, start[0], start[1])} />}
        </svg>
      </div>
    </div>
  );
}

/* ---------- La matrice ---------- */

const says = (target: string, talk: boolean) => (!talk ? 'écoute' : target.startsWith('ifb:') ? 'interrompt' : target.startsWith('pl:') ? 'parle sur' : 'parle à');

interface Over {
  who: string;
  what: string;
  says: string;
}

function MatrixView({ c, rights, reload, onOver }: { c: Config; rights: Rights; reload: () => void; onOver: (o: Over | null) => void }) {
  const [at, setAt] = useState('');
  const groups = (
    [
      ['IFB', c.ifbs.map((l) => ({ t: `ifb:${l.alias}`, n: l.alias }))],
      ['Partylines', c.partylines.map((l) => ({ t: `pl:${l.alias}`, n: l.alias }))],
      ['Panels', c.panels.map((p) => ({ t: `panel:${p.number}`, n: nameOf(p) }))],
      ['Ports', c.ports.map((p) => ({ t: `port:${p.number}`, n: portOf(p) }))],
    ] as [string, { t: string; n: string }[]][]
  ).filter(([, l]) => l.length);
  // Ce qu'elle peut relier : les partylines, la matrice et les IFB, ou les touches du panel vers un autre.
  const may = (edit: boolean, target: string) => (target.startsWith('pl:') ? rights.lines : target.startsWith('panel:') ? edit : rights.routing);
  const flip = (panel: number, target: string, x: { talk?: boolean; listen?: boolean }) => void setLink(c, panel, target, x).then((ok) => ok && reload());
  return (
    <div className="ic-lmw">
      <table className="ic-lmx" onMouseLeave={() => (setAt(''), onOver(null))}>
        <thead>
          <tr>
            <th className="co" rowSpan={2} />
            {groups.map(([g, l]) => (
              <th key={g} className="g" colSpan={l.length}>
                {g}
              </th>
            ))}
          </tr>
          <tr>
            {groups.flatMap(([, l]) =>
              l.map((x, i) => (
                <th key={x.t} className={`v${i ? '' : ' f'}`} title={x.n}>
                  <span>{x.n}</span>
                </th>
              )),
            )}
          </tr>
        </thead>
        <tbody>
          {c.panels.map((p) => (
            <tr key={p.number}>
              <th>
                <small>{two(p.number)}</small>
                {nameOf(p)}
              </th>
              {groups.flatMap(([, l]) =>
                l.map((x, i) => {
                  const f = i ? '' : 'f';
                  if (x.t === `panel:${p.number}`) return <td key={x.t} className={`${f} x`} />;
                  const k = linkOf(c, p.number, x.t);
                  const over = (talk: boolean) => {
                    setAt(`${p.number}>${x.t}`);
                    onOver({ who: nameOf(p), what: x.n, says: says(x.t, talk) });
                  };
                  return (
                    <td key={x.t} className={`${f}${at === `${p.number}>${x.t}` ? ' at' : ''}`} data-cell={`${p.number}>${x.t}`}>
                      <span>
                        <button type="button" className={k.talk ? 't' : ''} aria-pressed={k.talk} disabled={!may(p.edit, x.t)} aria-label={`${nameOf(p)} ${says(x.t, true)} ${x.n}`} onMouseEnter={() => over(true)} onClick={() => flip(p.number, x.t, { talk: !k.talk })}>
                          <Mic size={13} />
                        </button>
                        <button type="button" className={k.listen ? 'l' : ''} aria-pressed={k.listen} disabled={!may(p.edit, x.t)} aria-label={`${nameOf(p)} écoute ${x.n}`} onMouseEnter={() => over(false)} onClick={() => flip(p.number, x.t, { listen: !k.listen })}>
                          <Headphones size={13} />
                        </button>
                      </span>
                    </td>
                  );
                }),
              )}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/* ---------- La page ---------- */

export function LinksPage({ rights }: { rights: Rights }) {
  const [c, reload] = useConfig();
  const [matrix, setMatrix] = useState(false);
  const [kind, setKind] = useState<Kind>(rights.routing || !rights.lines ? 'ifb' : 'pl');
  const [over, setOver] = useState<Over | null>(null);
  const [ifb, setIfb] = useState<IfbDef | 'new' | null>(null);
  const [line, setLine] = useState<LineDef | 'new' | null>(null);
  if (!c) return null;
  if (!c.panels.length) return <Empty icon={SlidersHorizontal} text="Aucun panel" />;
  const ro = !(kind === 'ifb' ? rights.routing : rights.lines);
  const edit = (l: LineDef | 'new') => (kind === 'ifb' ? setIfb(l as IfbDef | 'new') : setLine(l));
  return (
    <div className="ic-lk">
      <div className="ic-lkh">
        <span className="st-segmented">
          <button type="button" className={matrix ? '' : 'on'} aria-pressed={!matrix} onClick={() => setMatrix(false)}>
            <Waypoints size={14} />
            Liens
          </button>
          <button type="button" className={matrix ? 'on' : ''} aria-pressed={matrix} onClick={() => setMatrix(true)}>
            <Grid3x3 size={14} />
            Matrice
          </button>
        </span>
        <span className="ic-sp" />
        {matrix ? (
          over && (
            <span className="ic-hint">
              <b>{over.who}</b> {over.says} <b>{over.what}</b>
            </span>
          )
        ) : (
          !ro && (
            <button type="button" className="ic-btn" onClick={() => edit('new')}>
              <Plus size={15} />
              {kind === 'ifb' ? 'IFB' : 'Partyline'}
            </button>
          )
        )}
      </div>
      {matrix ? <MatrixView c={c} rights={rights} reload={reload} onOver={setOver} /> : <LinksView c={c} kind={kind} ro={ro} reload={reload} onEdit={edit} />}
      <Foot c={c} kind={matrix ? undefined : kind} setKind={matrix ? undefined : setKind} />
      {ifb && <IfbEditor c={c} l={ifb === 'new' ? null : ifb} onClose={() => setIfb(null)} reload={reload} />}
      {line && <LineEditor c={c} l={line === 'new' ? null : line} onClose={() => setLine(null)} reload={reload} />}
    </div>
  );
}
