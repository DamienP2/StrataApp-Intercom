// La colonne de droite du bureau : répondre au dernier appelant, ce qui est en cours (toutes pages
// confondues), le journal des appels, le son (vumètre du micro, volume, casque ou haut-parleur),
// « Écoutes off » et « Couper micro ». Le pied du téléphone en reprend une partie.
import { useEffect, useRef, useSyncExternalStore } from 'react';
import { Headphones, Mic, MicOff, Undo2, Volume2 } from 'lucide-react';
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
      if (bar.current) bar.current.style.clipPath = `inset(0 ${(100 - shown * 100).toFixed(1)}% 0 0)`;
      id = requestAnimationFrame(draw);
    };
    draw();
    return () => cancelAnimationFrame(id);
  }, []);
  useAudio();
  if (audio.mic === 'denied') return <span className="ic-off">Refusé</span>;
  if (audio.mic === 'insecure') return <span className="ic-off">HTTPS requis</span>;
  return (
    <div className="ic-meter">
      <i ref={bar} />
    </div>
  );
}

export function VolumeRow() {
  useAudio();
  return (
    <div className="ic-rw">
      <Volume2 size={16} />
      <input type="range" className="ic-fd" min={0} max={100} value={audio.volume} aria-label="Volume" style={{ ['--v' as string]: `${audio.volume}%` }} onChange={(e) => audio.setVolume(Number(e.target.value))} />
      <span className="ic-vv">{audio.volume}</span>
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
    <div className="st-segmented ic-full">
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
  return (
    <PressButton className={`ic-reply${r?.on ? ' talk' : ringing ? ' call' : ''}`} on={!!r?.on} disabled={!r?.can || !canTalk} onStart={() => send({ op: 'reply', on: true })} onStop={() => send({ op: 'reply', on: false })}>
      {r?.on ? <Mic size={22} /> : <Undo2 size={22} />}
      <span>
        <small>{r?.on ? 'Parle' : 'Répondre'}</small>
        <b>{r?.alias ?? '—'}</b>
      </span>
      {(ringing || r?.on) && <time>{mmss(now - r!.at)}</time>}
    </PressButton>
  );
}

const STATES = { active: 'En cours', answered: 'Répondu', missed: 'Manqué' };

export function MuteButton({ st }: { st: PanelState }) {
  return (
    <button type="button" className={`ic-btn${st.muted ? ' red' : ''}`} aria-pressed={st.muted} onClick={() => send({ op: 'mute', on: !st.muted })}>
      <MicOff size={15} />
      {st.muted ? 'Micro coupé' : 'Couper micro'}
    </button>
  );
}

/** À qui on parle, qui on écoute : chacun se coupe (ou s'ouvre) d'ici. */
function Active({ st, canTalk }: { st: PanelState; canTalk: boolean }) {
  return (
    <section>
      <header>
        En cours<span>{st.active.length || ''}</span>
      </header>
      {st.active.length > 0 && (
        <div className="ic-on">
          {st.active.map((a) => (
            <div key={a.target}>
              <b>{a.alias}</b>
              <PressButton className={a.talk ? 't' : ''} on={a.talk} disabled={!canTalk || !a.canTalk} title={`Parler à ${a.alias}`} onStart={() => send({ op: 'targetTalk', target: a.target, on: true })} onStop={() => send({ op: 'targetTalk', target: a.target, on: false })}>
                <Mic size={14} />
              </PressButton>
              <button type="button" className={a.listen ? 'l' : ''} title={`Écouter ${a.alias}`} aria-pressed={a.listen} disabled={!a.canListen} onClick={() => send({ op: 'targetListen', target: a.target, on: !a.listen })}>
                <Headphones size={14} />
              </button>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

export function Side({ st, canTalk, tz }: { st: PanelState; canTalk: boolean; tz: string | null }) {
  return (
    <aside className="ic-side">
      <section>
        <ReplyButton st={st} canTalk={canTalk} />
      </section>
      <Active st={st} canTalk={canTalk} />
      <section className="grow">
        <header>Appels</header>
        <div className="ic-log">
          {st.calls.map((c, i) => (
            <div key={`${c.at}-${i}`} className={c.state}>
              <time>{hms(c.at, tz)}</time>
              <b>{c.alias}</b>
              <span>{STATES[c.state]}</span>
            </div>
          ))}
        </div>
      </section>
      <section>
        <header>Audio</header>
        <div className="ic-rw">
          <Mic size={16} />
          <MicMeter />
        </div>
        <VolumeRow />
        <OutputChoice />
      </section>
      <footer>
        <button type="button" className="ic-btn" onClick={() => send({ op: 'allOff' })}>
          Écoutes off
        </button>
        <MuteButton st={st} />
      </footer>
    </aside>
  );
}
