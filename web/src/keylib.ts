// Les touches : leurs icônes, ce qu'on peut y poser, les poser, les déplacer.
import { Ear, Headset, Layers, Phone, Plug, Users, type LucideIcon } from 'lucide-react';
import { confirmDialog, toast } from '@strata/ui';
import { api } from './api';
import { friendly } from './errors';
import type { KeyDef, KeyKind, SetupChoices } from './types';

export type Look = 'panel' | 'port' | 'pl' | 'ifb' | 'tel' | 'grp';

export const ICONS: Record<Look, LucideIcon> = { panel: Headset, port: Plug, pl: Users, ifb: Ear, tel: Phone, grp: Layers };

export function lookOf(k: KeyDef): Look {
  if (k.kind !== 'direct') return k.kind;
  return k.targets[0]?.startsWith('panel:') ? 'panel' : 'port';
}

export const two = (n: number) => String(n).padStart(2, '0');

/** Une chose de la palette, prête à devenir une touche. */
export interface Item {
  look: Look;
  label: string;
  note: string;
  key: KeyDef;
}

const item = (look: Look, kind: KeyKind, target: string, label: string, note: string, name: string): Item => ({
  look,
  label,
  note,
  key: { alias: label.toUpperCase().slice(0, 10), name, kind, targets: [target] },
});

/** Ce qu'un panel peut joindre, par famille. */
export function families(c: SetupChoices, panel: number): [string, Item[]][] {
  const l: [string, Item[]][] = [
    ['Panels', c.panels.filter((p) => p.number !== panel).map((p) => item('panel', 'direct', `panel:${p.number}`, p.name || `Panel ${two(p.number)}`, two(p.number), p.name))],
    ['Ports', c.ports.map((p) => item('port', 'direct', `port:${p.number}`, p.name || `Port ${p.number}`, String(p.number), p.name))],
    ['Partylines', c.partylines.map((p) => item('pl', 'pl', `pl:${p.alias}`, p.alias, p.name, p.name))],
    ['IFB', c.ifbs.map((p) => item('ifb', 'ifb', `ifb:${p.alias}`, p.alias, p.name, p.name))],
  ];
  return l.filter(([, x]) => x.length);
}

export async function attempt(f: () => Promise<unknown>): Promise<boolean> {
  try {
    await f();
    return true;
  } catch (e) {
    toast(friendly(e), 'error');
    return false;
  }
}

export const putKey = (panel: number, slot: number, key: KeyDef | null) => attempt(() => api('PUT', `/api/panels/${panel}/keys/${slot}`, { key }));

export async function dropKey(panel: number, slot: number, k: KeyDef): Promise<boolean> {
  if (!(await confirmDialog({ title: `Supprimer ${k.alias} ?`, confirm: 'Supprimer', danger: true }))) return false;
  return putKey(panel, slot, null);
}

export async function placeKey(panel: number, slot: number, key: KeyDef, old: KeyDef | null): Promise<boolean> {
  if (old && !(await confirmDialog({ title: `Remplacer ${old.alias} par ${key.alias} ?`, confirm: 'Remplacer' }))) return false;
  return putKey(panel, slot, key);
}

export const moveKey = (panel: number, from: number, to: number) => attempt(() => api('POST', `/api/panels/${panel}/swap`, { from, to }));
