// Le panel : son titre, ses pages, et sa grille de touches (8 × 4 au bureau, 2 colonnes au
// téléphone). Une touche : l'afficheur (alias, nom), les voyants parler (rouge), écouter (vert)
// et appel (ambre), son type, le bouton PARLER (RÉPONDRE quand elle appelle) et le bouton écoute
// avec le niveau de ce qu'elle fait entendre.
import { Headphones, Pencil, Plus } from 'lucide-react';
import { openContextMenu } from '@strata/ui';
import { PressButton } from './press';
import { send, useIc } from './session';
import type { KeyView, PanelItem, PanelState } from './types';

export function panelTitle(p: { number: number; name: string }, long = true): string {
  const n = `Panel ${String(p.number).padStart(2, '0')}`;
  return long && p.name ? `${n} · ${p.name}` : n;
}

export function Key({ k, slot, canTalk, edit, onEdit }: { k: KeyView | null; slot: number; canTalk: boolean; edit: boolean; onEdit: (slot: number) => void }) {
  const lv = useIc((s) => s.lv[slot] ?? 0);
  if (!k) {
    return (
      <div className={`ic-key empty${edit ? ' edit' : ''}`} onClick={edit ? () => onEdit(slot) : undefined}>
        {edit && <Plus size={18} />}
      </div>
    );
  }
  const cls = ['ic-key', k.talk && 'talk', k.listen && 'listen', k.call && 'call', edit && 'edit'].filter(Boolean).join(' ');
  return (
    <div className={cls}>
      <div className="ic-lcd">
        <b>{k.alias}</b>
        <small>{k.name}</small>
      </div>
      <div className="ic-leds">
        <span className={`ic-led${k.talk ? ' t' : ''}`} />
        <span className={`ic-led${k.listen ? ' l' : ''}`} />
        {k.call && <span className="ic-led c" />}
        {k.type && <span className="ic-typ">{k.type}</span>}
      </div>
      <div className="ic-act">
        <PressButton
          className="ic-tk"
          on={k.talk}
          disabled={!canTalk}
          onStart={() => send(k.call ? { op: 'answer', slot } : { op: 'talk', slot, on: true })}
          onStop={() => send({ op: 'talk', slot, on: false })}
        >
          {k.call ? 'RÉPONDRE' : 'PARLER'}
        </PressButton>
        <button type="button" className="ic-ls" aria-label="Écouter" onClick={() => send({ op: 'listen', slot, on: !k.listen })}>
          <i style={{ height: `${lv}%` }} />
          <Headphones size={15} />
        </button>
      </div>
      {edit && <button type="button" className="ic-cover" aria-label="Modifier" onClick={() => onEdit(slot)} />}
    </div>
  );
}

/** Les pages du panel. */
export function Pages({ n, page, onPage, short }: { n: number; page: number; onPage: (p: number) => void; short?: boolean }) {
  return (
    <div className="st-segmented ic-pages">
      {Array.from({ length: n }, (_, i) => (
        <button key={i} type="button" className={page === i ? 'on' : ''} onClick={() => onPage(i)}>
          {short ? i + 1 : `Page ${i + 1}`}
        </button>
      ))}
    </div>
  );
}

/** Le titre du panel ; plusieurs panels permis : un clic pour en changer. */
export function PanelSwitch({ st, panels, onPick, long = true }: { st: PanelState; panels: PanelItem[]; onPick: (n: number) => void; long?: boolean }) {
  const title = panelTitle(st.panel, long);
  if (panels.length < 2) return <h1>{title}</h1>;
  return (
    <h1>
      <button
        type="button"
        className="ic-switch"
        onClick={(e) =>
          openContextMenu(
            e,
            panels.map((p) => ({ label: panelTitle(p), onClick: () => onPick(p.number) })),
          )
        }
      >
        {title}
      </button>
    </h1>
  );
}

export function KeyGrid({ st, page, canTalk, edit, onEdit, phone }: { st: PanelState; page: number; canTalk: boolean; edit: boolean; onEdit: (slot: number) => void; phone?: boolean }) {
  const from = page * st.perPage;
  const keys = st.keys.slice(from, from + st.perPage);
  return (
    <div className={phone ? 'ic-pk' : 'ic-keys'}>
      {keys.map((k, i) => (phone && !k && !edit ? null : <Key key={from + i} k={k} slot={from + i} canTalk={canTalk} edit={edit} onEdit={onEdit} />))}
    </div>
  );
}

export function EditToggle({ on, onChange }: { on: boolean; onChange: (v: boolean) => void }) {
  return (
    <button type="button" className={`st-icon-btn ghost ic-edit${on ? ' on' : ''}`} title="Touches" aria-pressed={on} onClick={() => onChange(!on)}>
      <Pencil size={15} />
    </button>
  );
}
