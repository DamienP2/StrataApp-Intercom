// La pastille de la matrice : vert, tous ses ports arrivent ; orange, une partie ; rouge, aucun ;
// gris, aucun port réglé (ou le serveur injoignable).
import type { PanelState } from './types';

const TITLES = { ok: 'Reçue', partial: 'En partie', down: 'Rien ne vient', off: 'Aucun port' };

export function MatrixPill({ m, short, offline }: { m: PanelState['matrix']; short?: boolean; offline?: boolean }) {
  const state = offline ? 'off' : m.state;
  return (
    <span className={`ic-pill ${state}`} title={offline ? 'Hors ligne' : TITLES[m.state]}>
      <i />
      {m.name}
      {!short && m.link && <small>{m.link}</small>}
    </span>
  );
}
