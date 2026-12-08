// La colonne de droite du bureau : répondre au dernier appelant, le son (vumètre du micro,
// volume, casque ou haut-parleur), le journal des appels, « Tout écouter off » et « Couper
// micro ». Le pied du téléphone en reprend une partie.
import { useEffect, useRef, useSyncExternalStore } from 'react';
import { MicOff, Undo2 } from 'lucide-react';
import { audio, type Output } from './audio';
import { hms, mmss, useNow } from './clock';
import { PressButton } from './press';
import { send } from './session';
import type { PanelState } from './types';

export function useAudio() {
  return useSyncExternalStore(
    (f) => audio.subscribe(f),
    () => `${audio.volume}|${audio.output}|${audio.mic}`,
  );
}

/** Le vumètre du micro (crête, sur 60 dB), redessiné à chaque image sans React. */
export function MicMeter() {
  const bar = useRef<HTMLElement>(null);
  useEffect(() => {
    let id = 0;
    let shown = 0;
    const draw = () => {
      const p = audio.micPeak;
      const db = p > 1e-6 ? 20 * Math.log10(p) : -120;
      const target = Math.max(0, Math.min(1, (db + 60) / 60));
      // Montée tout de suite, retombée douce.
      shown = target > shown ? target : Math.max(target, shown - 0.02);
      if (bar.current) bar.current.style.width = `${(shown * 100).toFixed(1)}%`;
      id = requestAnimationFrame(draw);
    };
    draw();
    return () => cancelAnimationFrame(id);
  }, []);
  useAudio();
  if (audio.mic === 'denied') return <span className="ic-note">Refusé</span>;
  if (audio.mic === 'insecure') return <span className="ic-note">HTTPS requis</span>;
  return (
    <div className="ic-meter">
      <i ref={bar} />
    </div>
  );
}

export function VolumeRow() {
  useAudio();
  return (
    <div className="ic-row">
      <span>Volume</span>
      <input type="range" className="ic-fd" min={0} max={100} value={audio.volume} aria-label="Volume" style={{ ['--v' as string]: `${audio.volume}%` }} onChange={(e) => audio.setVolume(Number(e.target.value))} />
      <span className="ic-v">{audio.volume}</span>
    </div>
  );
}

function OutputChoice() {
  useAudio();
  const opts: [Output, string][] = [
    ['casque', 'Casque'],
    ['hp', 'Haut-parleur'],
  ];
  return (
    <div className="st-segmented">
      {opts.map(([v, l]) => (
        <button key={v} type="button" className={audio.output === v ? 'on' : ''} onClick={() => audio.setOutput(v)}>
          {l}
        </button>
      ))}
    </div>
  );
}

/** Répondre au dernier appelant (appui court : verrouillé ; long : momentané). */
export function ReplyButton({ st, canTalk }: { st: PanelState; canTalk: boolean }) {
  const now = useNow(500);
  const r = st.reply;
  const ringing = !!r && r.active && !st.calls[0]?.answered;
  const cls = r?.on ? ' talk' : ringing ? ' call' : '';
  return (
    <PressButton
      className={`ic-reply${cls}`}
      on={!!r?.on}
      disabled={!r || !canTalk}
      onStart={() => send({ op: 'reply', on: true })}
      onStop={() => send({ op: 'reply', on: false })}
    >
      <Undo2 size={22} />
      <div>
        <b>Répondre</b>
        <small>{r?.alias ?? '—'}</small>
      </div>
      {r && <span className="ic-tm">{mmss(now - r.at)}</span>}
    </PressButton>
  );
}

const STATES = { active: 'en cours', answered: 'répondu', missed: 'manqué' };

export function MuteButton({ st }: { st: PanelState }) {
  return (
    <button type="button" className={`ic-btn danger${st.muted ? ' on' : ''}`} aria-pressed={st.muted} onClick={() => send({ op: 'mute', on: !st.muted })}>
      <MicOff size={15} />
      {st.muted ? 'Micro coupé' : 'Couper micro'}
    </button>
  );
}

export function Side({ st, canTalk, tz }: { st: PanelState; canTalk: boolean; tz: string | null }) {
  return (
    <aside className="ic-right">
      <section className="ic-ins">
        <header>Appel</header>
        <div className="ic-ib">
          <ReplyButton st={st} canTalk={canTalk} />
        </div>
      </section>
      <section className="ic-ins">
        <header>Audio</header>
        <div className="ic-ib">
          <div className="ic-row">
            <span>Micro</span>
            <MicMeter />
          </div>
          <VolumeRow />
          <div className="ic-row">
            <span>Sortie</span>
            <OutputChoice />
          </div>
        </div>
      </section>
      <section className="ic-ins ic-grow">
        <header>Appels</header>
        <div className="ic-ib">
          <div className="ic-log">
            {st.calls.map((c, i) => (
              <div key={`${c.at}-${i}`} className={c.state}>
                <em>{hms(c.at, tz)}</em>
                <b>{c.alias}</b>
                <span>{STATES[c.state]}</span>
              </div>
            ))}
          </div>
        </div>
      </section>
      <div className="ic-foot">
        <button type="button" className="ic-btn" onClick={() => send({ op: 'allOff' })}>
          Tout écouter off
        </button>
        <MuteButton st={st} />
      </div>
    </aside>
  );
}
