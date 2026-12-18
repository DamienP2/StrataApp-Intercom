// La pastille de la matrice : vert, tous ses ports arrivent ; orange, une partie ; rouge, aucun ;
// gris, aucun port réglé (ou le serveur injoignable).
import type { PanelState } from './types';

const TITLES = { ok: 'Reçue', partial: 'En partie', down: 'Rien ne vient', off: 'Aucun port' };

/** Ce que le son a manqué (rien si tout est passé). */
function missed(a?: PanelState['audio']): string {
  if (!a) return '';
  const parts: string[] = [];
  if (a.holes) parts.push(`${a.holes} trous`);
  if (a.late) parts.push(`${a.late} retards`);
  if (a.underruns) parts.push(`${a.underruns} manques`);
  return parts.join(' · ');
}

export function MatrixPill({ m, short, offline, audio }: { m: PanelState['matrix']; short?: boolean; offline?: boolean; audio?: PanelState['audio'] }) {
  const state = offline ? 'off' : m.state;
  const lost = short ? '' : missed(audio);
  return (
    <span className={`ic-pill ${state}`} title={offline ? 'Hors ligne' : TITLES[m.state]}>
      <i />
      {m.name}
      {!short && m.link && <small>{m.link}</small>}
      {lost && <small>{lost}</small>}
    </span>
  );
}
