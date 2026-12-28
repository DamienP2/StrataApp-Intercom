// Un panel à distance : on vérifie son micro et son casque, on l'ouvre ; c'est ensuite le panel de la
// régie, touches et appels compris (au téléphone comme sur un ordinateur).
import { useEffect, useState } from 'react';
import { Headphones, LogOut, Mic, Volume2 } from 'lucide-react';
import { audio } from '../audio';
import { KeyGrid, PageTabs } from '../Keys';
import { two } from '../keylib';
import { useNarrow } from '../narrow';
import { Phone } from '../Phone';
import { MatrixPill } from '../Pill';
import { useIc } from '../session';
import { MicMeter, Side, useAudio } from '../Side';
import { join, leave, look, type Why } from './link';

const SAID: Record<Why, [string, string]> = {
  unknown: ['Adresse inconnue', 'Demandez la bonne à la régie'],
  busy: ['Panel déjà ouvert ailleurs', 'Une seule personne à la fois'],
  later: ['Trop d’essais', 'Réessayez dans quelques minutes'],
  cut: ['La régie a coupé la liaison', ''],
  moved: ['Ouvert dans un autre onglet', ''],
  left: ['Panel fermé', ''],
};

export function Remote() {
  const [name, setName] = useState('');
  const [why, setWhy] = useState<Why | null>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    void look().then((r) => {
      setName(r.name ?? '');
      setWhy(r.why ?? null);
      if (r.name) document.title = `${r.name} · Intercom`;
    });
  }, []);
  // L'écran reste allumé : éteint, le téléphone couperait le son.
  useEffect(() => {
    if (!open) return;
    let lock: WakeLockSentinel | null = null;
    const take = () => {
      if (document.visibilityState === 'visible') navigator.wakeLock?.request('screen').then((l) => (lock = l), () => {});
    };
    take();
    document.addEventListener('visibilitychange', take);
    return () => {
      document.removeEventListener('visibilitychange', take);
      void lock?.release();
    };
  }, [open]);
  const close = (w: Why) => {
    setWhy(w);
    setOpen(false);
  };
  if (open)
    return (
      <Panel
        onLeave={() => {
          leave();
          close('left');
        }}
      />
    );
  return (
    <Door
      name={name}
      why={why}
      onOpen={() => {
        setWhy(null);
        setOpen(true);
        join(close);
      }}
    />
  );
}

function MicState() {
  useAudio();
  if (audio.mic === 'on') return <MicMeter />;
  if (audio.mic === 'denied') return <em className="no">Refusé</em>;
  if (audio.mic === 'insecure') return <em className="no">Indisponible</em>;
  return <em>Autoriser</em>;
}

function Door({ name, why, onOpen }: { name: string; why: Why | null; onOpen: () => void }) {
  const [title, sub] = why ? SAID[why] : [name, ''];
  return (
    <div className="rm">
      <span className="rm-logo">
        <Headphones size={30} />
      </span>
      <h1>{title}</h1>
      <p>{sub || (why ? name : name && 'Intercom')}</p>
      {name && (
        <>
          <div className="rm-chk">
            <button type="button" onClick={() => void audio.start(true)}>
              <Mic size={17} />
              Micro
              <MicState />
            </button>
            <button type="button" onClick={() => void audio.start(false).then(() => audio.chime())}>
              <Volume2 size={17} />
              Casque
              <em>Écouter un son</em>
            </button>
          </div>
          <span className="ic-sp" />
          <button type="button" className="rm-go" onClick={onOpen}>
            {why ? 'Rouvrir' : 'Ouvrir le panel'}
          </button>
        </>
      )}
    </div>
  );
}

function Panel({ onLeave }: { onLeave: () => void }) {
  const st = useIc((s) => s.state);
  const online = useIc((s) => s.online);
  const narrow = useNarrow();
  const [want, setPage] = useState(0);
  const quit = (
    <button type="button" className="ic-x" title="Fermer le panel" aria-label="Fermer le panel" onClick={onLeave}>
      <LogOut size={16} />
    </button>
  );
  if (!st || st.gone)
    return (
      <div className="rm">
        <h1>Connexion…</h1>
        <span className="ic-sp" />
        {quit}
      </div>
    );
  const page = Math.min(want, st.pages - 1);
  const title = (
    <>
      <b className="ic-who">{st.panel.name || `Panel ${two(st.panel.number)}`}</b>
      {!online && <span className="ic-off">Connexion…</span>}
    </>
  );
  if (narrow) return <Phone st={st} title={title} end={quit} canTalk page={page} onPage={setPage} />;
  return (
    <div className="ic rm-desk">
      <header>
        {title}
        <span className="ic-sp" />
        <MatrixPill m={st.matrix} offline={!online} short />
        {quit}
      </header>
      <div className="ic-shell">
        <main>
          <div className="ic-bar">
            <PageTabs keys={st.keys} pages={st.pages} perPage={st.perPage} page={page} onPage={setPage} />
          </div>
          <KeyGrid st={st} page={page} canTalk />
        </main>
        <Side st={st} canTalk tz={null} />
      </div>
    </div>
  );
}
