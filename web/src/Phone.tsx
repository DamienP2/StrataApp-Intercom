// Le panel au téléphone : son nom et la matrice, le bandeau de l'appel (Répondre), les pages, les
// touches sur deux colonnes, puis le volume, le casque et « Couper micro ».
import { Headphones, Volume2 } from 'lucide-react';
import { audio } from './audio';
import { KeyGrid, Pages, PanelSwitch } from './Panel';
import { PressButton } from './press';
import { MuteButton, VolumeRow, useAudio } from './Side';
import { send } from './session';
import { MatrixPill } from './Pill';
import type { PanelItem, PanelState } from './types';

export function Phone({ st, panels, onPick, canTalk, page, onPage, edit, onEdit }: { st: PanelState; panels: PanelItem[]; onPick: (n: number) => void; canTalk: boolean; page: number; onPage: (p: number) => void; edit: boolean; onEdit: (slot: number) => void }) {
  useAudio();
  const call = st.calls[0];
  const ringing = call && call.state === 'active' && !call.answered;
  const hp = audio.output === 'hp';
  return (
    <div className="ic-phone">
      <div className="ic-pt">
        <div className="ic-ptitle">
          <PanelSwitch st={st} panels={panels} onPick={onPick} long={false} />
        </div>
        <MatrixPill m={st.matrix} short />
      </div>
      {(ringing || st.reply?.on) && call && (
        <div className={`ic-banner${st.reply?.on ? ' talk' : ''}`}>
          <div>
            <b>{call.alias}</b>
            <small>{st.reply?.on ? 'en ligne' : 'appelle'}</small>
          </div>
          <PressButton className="ic-go" on={!!st.reply?.on} disabled={!canTalk} onStart={() => send({ op: 'reply', on: true })} onStop={() => send({ op: 'reply', on: false })}>
            Répondre
          </PressButton>
        </div>
      )}
      {st.pages > 1 && (
        <div className="ic-pseg">
          <Pages n={st.pages} page={page} onPage={onPage} short />
        </div>
      )}
      <KeyGrid st={st} page={page} canTalk={canTalk} edit={edit} onEdit={onEdit} phone />
      <div className="ic-pf">
        <VolumeRow />
        <button type="button" className={`ic-btn${hp ? '' : ' on'}`} onClick={() => audio.setOutput(hp ? 'casque' : 'hp')}>
          {hp ? <Volume2 size={15} /> : <Headphones size={15} />}
          {hp ? 'Haut-parleur' : 'Casque'}
        </button>
        <MuteButton st={st} />
      </div>
    </div>
  );
}
