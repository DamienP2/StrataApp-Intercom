import type React from 'react';
// Le panel au téléphone : son nom et la matrice, répondre à l'appel, les pages, les touches sur
// deux colonnes, puis le volume, le casque et « Couper micro ».
import { Headphones, Volume2 } from 'lucide-react';
import { audio } from './audio';
import { KeyGrid, PageTabs } from './Keys';
import { MatrixPill } from './Pill';
import { MuteButton, ReplyButton, VolumeRow, useAudio } from './Side';
import type { PanelState } from './types';

export function Phone({ st, title, end, canTalk, page, onPage }: { st: PanelState; title: React.ReactNode; end?: React.ReactNode; canTalk: boolean; page: number; onPage: (p: number) => void }) {
  useAudio();
  const call = st.calls[0];
  const ringing = call && call.state === 'active' && !call.answered;
  const hp = audio.output === 'hp';
  return (
    <div className="ic-phone">
      <header>
        {title}
        <span className="ic-sp" />
        <MatrixPill m={st.matrix} short />
        {end}
      </header>
      {(ringing || st.reply?.on) && <ReplyButton st={st} canTalk={canTalk} />}
      <PageTabs keys={st.keys} pages={st.pages} perPage={st.perPage} page={page} onPage={onPage} />
      <KeyGrid st={st} page={page} canTalk={canTalk} phone />
      <footer>
        <div className="ic-line">
          <VolumeRow />
          <button type="button" className="ic-btn" aria-label={hp ? 'Haut-parleur' : 'Casque'} title={hp ? 'Haut-parleur' : 'Casque'} onClick={() => audio.setOutput(hp ? 'casque' : 'hp')}>
            {hp ? <Volume2 size={17} /> : <Headphones size={17} />}
          </button>
        </div>
        <MuteButton st={st} />
      </footer>
    </div>
  );
}
