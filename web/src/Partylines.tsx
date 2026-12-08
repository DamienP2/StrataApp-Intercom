// L'onglet Partylines : chaque partyline, qui y parle (rouge) et qui l'écoute (vert), et pour ce
// panel, y parler et l'écouter (sans touche).
import { Activity, Headphones } from 'lucide-react';
import { Empty } from '@strata/ui';
import { PressButton } from './press';
import { send, useIc } from './session';
import type { PanelState, Who } from './types';

function Chips({ who, cls }: { who: Who[]; cls: string }) {
  return (
    <>
      {who.map((w) => (
        <span key={`${cls}${w.number}`} className={`ic-chip ${cls}`}>
          {w.name || `Panel ${String(w.number).padStart(2, '0')}`}
        </span>
      ))}
    </>
  );
}

export function Partylines({ st, canTalk }: { st: PanelState; canTalk: boolean }) {
  const pl = useIc((s) => s.pl);
  if (!st.partylines.length) return <Empty icon={Activity} text="Aucune partyline" />;
  return (
    <div className="ic-pls">
      {st.partylines.map((l, i) => (
        <div key={l.alias} className={['ic-pl', l.talk && 'talk', l.listen && 'listen'].filter(Boolean).join(' ')}>
          <div className="ic-lcd">
            <b>{l.alias}</b>
            <small>{l.name}</small>
          </div>
          <div className="ic-who">
            <Chips who={l.talkers} cls="t" />
            <Chips who={l.listeners.filter((w) => !l.talkers.some((t) => t.number === w.number))} cls="l" />
          </div>
          <div className="ic-act">
            <PressButton className="ic-tk" on={l.talk} disabled={!canTalk} onStart={() => send({ op: 'plTalk', alias: l.alias, on: true })} onStop={() => send({ op: 'plTalk', alias: l.alias, on: false })}>
              PARLER
            </PressButton>
            <button type="button" className="ic-ls" aria-label="Écouter" onClick={() => send({ op: 'plListen', alias: l.alias, on: !l.listen })}>
              <i style={{ height: `${pl[i] ?? 0}%` }} />
              <Headphones size={15} />
            </button>
          </div>
        </div>
      ))}
    </div>
  );
}
