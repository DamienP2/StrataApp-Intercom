// La grille de touches : 8 × 4 au bureau, 2 colonnes au téléphone. Toute la case parle (rouge ;
// ambre quand on appelle : elle répond), le bas écoute (vert) avec le niveau. En réglage : on
// glisse une chose de la palette sur une case, une touche sur une autre ; un clic ouvre sa fenêtre.
import { useState, type DragEvent } from 'react';
import { Headphones, Mic, Plus, Search, Trash2, Undo2 } from 'lucide-react';
import { ICONS, dropKey, families, lookOf, moveKey, placeKey, type Item } from './keylib';
import { PressButton } from './press';
import { send, useIc } from './session';
import type { KeyDef, KeyView, PanelState, SetupChoices } from './types';

const ITEM = 'application/x-intercom-item';
const SLOT = 'application/x-intercom-slot';
const takes = (e: DragEvent) => e.dataTransfer.types.includes(ITEM) || e.dataTransfer.types.includes(SLOT);

export function Level({ v }: { v: number }) {
  return (
    <span className="ic-lv">
      <i style={{ width: `${v}%` }} />
    </span>
  );
}

function Key({ k, slot, canTalk }: { k: KeyView; slot: number; canTalk: boolean }) {
  const lv = useIc((s) => s.lv[slot] ?? 0);
  const I = ICONS[lookOf(k)];
  const talks = k.canTalk !== false;
  const listens = k.canListen !== false;
  return (
    <div className={['ic-k', k.talk && 'talk', k.listen && 'listen', k.call && 'call'].filter(Boolean).join(' ')}>
      <PressButton
        className="ic-t"
        on={k.talk}
        disabled={!canTalk || !talks}
        onStart={() => send(k.call ? { op: 'answer', slot } : { op: 'talk', slot, on: true })}
        onStop={() => send({ op: 'talk', slot, on: false })}
      >
        <span className="ic-kh">
          <b>{k.alias}</b>
          <I size={14} />
        </span>
        {k.name.toUpperCase() !== k.alias.toUpperCase() && <small>{k.name}</small>}
        <em>
          {talks && (k.call ? <Undo2 size={16} /> : <Mic size={16} />)}
          {talks ? (k.call ? 'Répondre' : k.talk && 'Parle') : k.call && 'Appelle'}
        </em>
      </PressButton>
      <button type="button" className="ic-l" aria-label={`Écouter ${k.alias}`} aria-pressed={k.listen} disabled={!listens} onClick={() => send({ op: 'listen', slot, on: !k.listen })}>
        {listens && (
          <>
            <Headphones size={15} />
            <Level v={lv} />
          </>
        )}
      </button>
    </div>
  );
}

export function KeyGrid({ st, page, canTalk, phone }: { st: PanelState; page: number; canTalk: boolean; phone?: boolean }) {
  const from = page * st.perPage;
  return (
    <div className="ic-keys">
      {st.keys.slice(from, from + st.perPage).map((k, i) =>
        k ? <Key key={from + i} k={k} slot={from + i} canTalk={canTalk} /> : phone ? null : <div key={from + i} className="ic-k none" />,
      )}
    </div>
  );
}

/** Les pages, en onglets ; un point ambre : on appelle sur une touche d'une autre page. */
export function PageTabs({ keys, pages, perPage, page, onPage, edit }: { keys: (KeyDef | KeyView | null)[]; pages: number; perPage: number; page: number; onPage: (p: number) => void; edit?: boolean }) {
  if (pages < 2) return null;
  return (
    <div className="ic-tabs" role="tablist">
      {Array.from({ length: pages }, (_, i) => {
        const l = keys.slice(i * perPage, (i + 1) * perPage).filter(Boolean) as KeyView[];
        const call = !edit && i !== page && l.some((k) => k.call);
        return (
          <button key={i} type="button" role="tab" aria-selected={page === i} className={page === i ? 'on' : ''} onClick={() => onPage(i)} onDragEnter={(e) => edit && takes(e) && onPage(i)}>
            {call && <span className="ic-dot" />}
            Page {i + 1}
            {l.length > 0 && <small>{l.length}</small>}
          </button>
        );
      })}
    </div>
  );
}

const plain = (s: string) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();

function Palette({ choices, panel }: { choices: SetupChoices; panel: number }) {
  const [q, setQ] = useState('');
  const hit = (i: Item) => plain(`${i.label} ${i.note}`).includes(plain(q.trim()));
  return (
    <nav className="ic-pal">
      <label className="ic-find">
        <Search size={14} />
        <input type="search" value={q} placeholder="Rechercher" onChange={(e) => setQ(e.target.value)} />
      </label>
      {families(choices, panel).map(([t, all]) => {
        const l = all.filter(hit);
        if (!l.length) return null;
        const I = ICONS[l[0].look];
        return (
          <div key={t}>
            <h4>
              {t}
              <small>{l.length}</small>
            </h4>
            {l.map((i) => (
              <div key={i.key.targets[0]} className="ic-item" draggable onDragStart={(e) => e.dataTransfer.setData(ITEM, JSON.stringify(i.key))}>
                <I size={14} />
                <span>{i.label}</span>
                {i.note !== i.label && <small>{i.note}</small>}
              </div>
            ))}
          </div>
        );
      })}
    </nav>
  );
}

/** Les touches d'un panel à régler : la palette, et la page ouverte. `onDone` : à relire. */
export function KeysEditor({ panel, keys, perPage, page, choices, onEdit, onDone }: { panel: number; keys: (KeyDef | null)[]; perPage: number; page: number; choices: SetupChoices | null; onEdit: (slot: number) => void; onDone?: () => void }) {
  const [over, setOver] = useState<number | null>(null);
  const from = page * perPage;
  const drop = async (e: DragEvent, slot: number) => {
    e.preventDefault();
    setOver(null);
    const s = e.dataTransfer.getData(SLOT);
    const i = e.dataTransfer.getData(ITEM);
    if (s) {
      if (Number(s) !== slot && (await moveKey(panel, Number(s), slot))) onDone?.();
    } else if (i && (await placeKey(panel, slot, JSON.parse(i) as KeyDef, keys[slot] ?? null))) onDone?.();
  };
  return (
    <div className="ic-work">
      {choices && <Palette choices={choices} panel={panel} />}
      <div className="ic-keys">
        {Array.from({ length: perPage }, (_, i) => {
          const slot = from + i;
          const k = keys[slot] ?? null;
          const I = k && ICONS[lookOf(k)];
          return (
            <div
              key={slot}
              className={['ic-k edit', !k && 'none', over === slot && 'over'].filter(Boolean).join(' ')}
              data-slot={slot}
              draggable={!!k}
              onDragStart={(e) => e.dataTransfer.setData(SLOT, String(slot))}
              onDragOver={(e) => {
                if (!takes(e)) return;
                e.preventDefault();
                setOver(slot);
              }}
              onDragLeave={() => setOver((o) => (o === slot ? null : o))}
              onDrop={(e) => void drop(e, slot)}
            >
              <button type="button" className="ic-t" aria-label={k ? `Modifier ${k.alias}` : 'Ajouter une touche'} onClick={() => onEdit(slot)}>
                {k ? (
                  <>
                    <span className="ic-kh">
                      <b>{k.alias}</b>
                    </span>
                    {k.name.toUpperCase() !== k.alias.toUpperCase() && <small>{k.name}</small>}
                  </>
                ) : (
                  <Plus size={18} />
                )}
              </button>
              {k && I && (
                <span className="ic-ke">
                  <I size={14} />
                  <span />
                  {k.canTalk === false && <Headphones size={13} aria-label="Écoute seulement" />}
                  {k.canListen === false && <Mic size={13} aria-label="Parle seulement" />}
                  <button type="button" aria-label={`Supprimer ${k.alias}`} onClick={() => void dropKey(panel, slot, k).then((ok) => ok && onDone?.())}>
                    <Trash2 size={14} />
                  </button>
                </span>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
