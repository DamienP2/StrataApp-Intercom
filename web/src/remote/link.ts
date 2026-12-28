// L'adresse d'un panel à distance, et ce navigateur-ci.
import { audio } from '../audio';
import { closePanel, openRemote } from '../session';

/** Pourquoi on n'est pas, ou plus, relié. */
export type Why = 'unknown' | 'busy' | 'later' | 'cut' | 'moved' | 'left';

const token = location.pathname.split('/')[2] ?? '';

/** Le même navigateur reprend sa place après une coupure ou une page rechargée. */
const me = (() => {
  const make = () => Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, '0')).join('');
  try {
    const old = sessionStorage.getItem('intercom.me');
    if (old) return old;
    const id = make();
    sessionStorage.setItem('intercom.me', id);
    return id;
  } catch {
    return make();
  }
})();

// Dehors, on ne sait pas s'il y a un casque.
audio.echo = true;

/** Le nom du panel, ou pourquoi il ne s'ouvre pas. */
export async function look(): Promise<{ name?: string; why?: Why }> {
  for (;;) {
    try {
      return await (await fetch(`/l/api/info/${encodeURIComponent(token)}`)).json();
    } catch {
      await new Promise((r) => setTimeout(r, 2000));
    }
  }
}

export function join(onEnd: (why: Why) => void) {
  void audio.start(true);
  openRemote(`/l/api/ws?k=${encodeURIComponent(token)}&me=${me}`, (why) => {
    audio.release();
    onEnd(why as Why);
  });
}

export function leave() {
  closePanel();
  audio.release();
}
