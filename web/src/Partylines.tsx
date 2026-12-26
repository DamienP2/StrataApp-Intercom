// La vue Partylines : chaque partyline, qui y parle (rouge), qui l'écoute, et pour ce panel, y
// parler (la case) et l'écouter (le bas), sans touche ; si une touche la joint, selon ses droits.
import { Activity, Headphones, Mic, Users } from 'lucide-react';
import { Empty } from '@strata/ui';
import { Level } from './Keys';
import { two } from './keylib';
import { PressButton } from './press';
import { send, useIc } from './session';
import type { PanelState, PlView, Who } from './types';

const nameOf = (w: Who) => w.name || `Panel ${two(w.number)}`;

function Line({ l, i, canTalk }: { l: PlView; i: number; canTalk: boolean }) {
  const lv = useIc((s) => s.pl[i] ?? 0);
  return (
    <div className={['ic-k big', l.talk && 'talk', l.listen && 'listen'].filter(Boolean).join(' ')}>
      <PressButton className="ic-t" on={l.talk} disabled={!canTalk || !l.canTalk} onStart={() => send({ op: 'plTalk', alias: l.alias, on: true })} onStop={() => send({ op: 'plTalk', alias: l.alias, on: false })}>
        <span className="ic-kh">
          <b>{l.alias}</b>
          <Users size={15} />
        </span>
        <small>{l.name}</small>
        <span className="ic-ppl">
          {l.talkers.map((w) => (
            <span key={`t${w.number}`} className="t">
              <Mic size={12} />
              {nameOf(w)}
            </span>
          ))}
          {l.listeners
            .filter((w) => !l.talkers.some((t) => t.number === w.number))
            .map((w) => (
              <span key={w.number}>
                <Headphones size={12} />
                {nameOf(w)}
              </span>
            ))}
        </span>
        <em>
          {l.canTalk && <Mic size={18} />}
          {l.talk && 'Parle'}
        </em>
      </PressButton>
      <button type="button" className="ic-l" aria-label={`Écouter ${l.alias}`} aria-pressed={l.listen} disabled={!l.canListen} onClick={() => send({ op: 'plListen', alias: l.alias, on: !l.listen })}>
        {l.canListen && (
          <>
            <Headphones size={16} />
            <Level v={lv} />
          </>
        )}
      </button>
    </div>
  );
}

export function Partylines({ st, canTalk }: { st: PanelState; canTalk: boolean }) {
  if (!st.partylines.length) return <Empty icon={Activity} text="Aucune partyline" />;
  return (
    <div className="ic-lines">
      {st.partylines.map((l, i) => (
        <Line key={l.alias} l={l} i={i} canTalk={canTalk} />
      ))}
    </div>
  );
}
