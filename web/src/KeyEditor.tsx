// Régler une touche (droits `intercom.keys`, `intercom.keys.all`) : son alias, son nom, son type et sa cible (un port de
// la matrice, un panel, une partyline, un IFB ; plusieurs pour un groupe).
import { useState } from 'react';
import { Headphones, Mic } from 'lucide-react';
import { Dropdown, Field, Modal, TextInput, toast, type DropOption } from '@strata/ui';
import { api } from './api';
import { friendly } from './errors';
import { dropKey } from './keylib';
import { usePoll } from './poll';
import type { KeyDef, KeyKind, SetupChoices } from './types';

const KINDS: [KeyKind, string][] = [
  ['direct', 'Direct'],
  ['pl', 'PL'],
  ['ifb', 'IFB'],
  ['tel', 'TEL'],
  ['grp', 'GRP'],
];

/** Ce qu'une touche de ce type peut joindre. */
function targets(c: SetupChoices, kind: KeyKind, panel: number): DropOption[] {
  const port = c.ports.map((p) => ({ value: `port:${p.number}`, label: p.name || `Port ${p.number}`, note: String(p.number), group: 'Ports' }));
  const panels = c.panels.filter((p) => p.number !== panel).map((p) => ({ value: `panel:${p.number}`, label: p.name || `Panel ${p.number}`, note: String(p.number).padStart(2, '0'), group: 'Panels' }));
  switch (kind) {
    case 'pl':
      return c.partylines.map((l) => ({ value: `pl:${l.alias}`, label: l.alias, note: l.name }));
    case 'ifb':
      return c.ifbs.map((l) => ({ value: `ifb:${l.alias}`, label: l.alias, note: l.name }));
    case 'tel':
      return port;
    default:
      return [...port, ...panels];
  }
}

/** Le nom proposé pour une cible. */
function suggest(c: SetupChoices, t: string): { alias: string; name: string } {
  const [k, v] = [t.slice(0, t.indexOf(':')), t.slice(t.indexOf(':') + 1)];
  if (k === 'port') {
    const p = c.ports.find((x) => String(x.number) === v);
    return { alias: (p?.name || `PORT ${v}`).toUpperCase().slice(0, 10), name: p?.name ?? '' };
  }
  if (k === 'panel') {
    const p = c.panels.find((x) => String(x.number) === v);
    return { alias: (p?.name || `PANEL ${v}`).toUpperCase().slice(0, 10), name: p?.name ?? '' };
  }
  const l = (k === 'pl' ? c.partylines : c.ifbs).find((x) => x.alias === v);
  return { alias: v.slice(0, 10), name: l?.name ?? '' };
}

export function KeyEditor({ panel, slot, current, onClose, onDone }: { panel: number; slot: number; current: KeyDef | null; onClose: () => void; onDone?: () => void }) {
  const [c] = usePoll<SetupChoices>('/api/setup', 60_000);
  const [k, setK] = useState<KeyDef>(current ?? { alias: '', name: '', kind: 'direct', targets: [] });
  const [busy, setBusy] = useState(false);
  const talks = k.canTalk !== false;
  const listens = k.canListen !== false;
  const save = async (key: KeyDef) => {
    setBusy(true);
    try {
      await api('PUT', `/api/panels/${panel}/keys/${slot}`, { key });
      onDone?.();
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const opts = c ? targets(c, k.kind, panel) : [];
  const pick = (t: string) => {
    const s = c ? suggest(c, t) : { alias: '', name: '' };
    setK({ ...k, targets: [t], alias: k.alias || s.alias, name: k.name || s.name });
  };
  const toggle = (t: string) => setK({ ...k, targets: k.targets.includes(t) ? k.targets.filter((x) => x !== t) : [...k.targets, t] });
  return (
    <Modal
      title={`Touche ${(slot % 32) + 1} · page ${Math.floor(slot / 32) + 1}`}
      onClose={onClose}
      onSubmit={() => void save(k)}
      footer={
        <>
          {current && (
            <button type="button" className="st-btn danger" disabled={busy} onClick={() => void dropKey(panel, slot, current).then((ok) => ok && (onDone?.(), onClose()))}>
              Supprimer
            </button>
          )}
          <span className="st-spacer" />
          <button type="button" className="st-btn" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || !k.alias.trim() || !k.targets.length}>
            Enregistrer
          </button>
        </>
      }
    >
      <div className="ic-form">
        <Field label="Type" group>
          <div className="st-segmented">
            {KINDS.map(([v, l]) => (
              <button key={v} type="button" className={k.kind === v ? 'on' : ''} onClick={() => setK({ ...k, kind: v, targets: v === 'grp' ? k.targets : k.targets.slice(0, 1).filter((t) => c && targets(c, v, panel).some((o) => o.value === t)) })}>
                {l}
              </button>
            ))}
          </div>
        </Field>
        {k.kind === 'grp' ? (
          <Field label="Cibles" group>
            <div className="ic-picks">
              {opts.map((o) => (
                <button key={o.value} type="button" className={`ic-pick${k.targets.includes(o.value) ? ' on' : ''}`} onClick={() => toggle(o.value)}>
                  {o.label}
                </button>
              ))}
            </div>
          </Field>
        ) : (
          <Field label="Cible" group>
            <Dropdown value={k.targets[0] ?? ''} options={opts} onChange={pick} placeholder="—" />
          </Field>
        )}
        <Field label="Permet" group>
          <div className="ic-chips">
            <button type="button" className={talks ? 'talk' : ''} aria-pressed={talks} disabled={talks && !listens} onClick={() => setK({ ...k, canTalk: !talks })}>
              <Mic size={12} />
              Parler
            </button>
            <button type="button" className={listens ? 'listen' : ''} aria-pressed={listens} disabled={listens && !talks} onClick={() => setK({ ...k, canListen: !listens })}>
              <Headphones size={12} />
              Écouter
            </button>
          </div>
        </Field>
        <Field label="Alias">
          <TextInput value={k.alias} maxLength={10} onChange={(v) => setK({ ...k, alias: v.toUpperCase() })} />
        </Field>
        <Field label="Nom">
          <TextInput value={k.name} maxLength={40} onChange={(v) => setK({ ...k, name: v })} />
        </Field>
      </div>
    </Modal>
  );
}
