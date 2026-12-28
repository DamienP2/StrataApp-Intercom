// Le son du panel dans le navigateur : le micro (capturé par l'AudioWorklet en blocs de 10 ms,
// PCM 16 bits 48 kHz) part par le WebSocket du panel ; le haut-parleur en revient (même format)
// et se joue avec son tampon de gigue. Le navigateur annule l'écho en haut-parleur ; en
// haut-parleur, le son baisse aussi pendant qu'on parle.
//
// Le micro demande le HTTPS (le Core le donne) et un geste de la personne (le premier appui).

export type Output = 'casque' | 'hp';

const VOL_KEY = 'intercom.volume';
const OUT_KEY = 'intercom.output';

function stored<T>(k: string, ok: (v: string) => T | null, d: T): T {
  try {
    const v = localStorage.getItem(k);
    return (v === null ? null : ok(v)) ?? d;
  } catch {
    return d;
  }
}

function keep(k: string, v: string) {
  try {
    localStorage.setItem(k, v);
  } catch {
    /* rien à garder */
  }
}

type Fn = () => void;

class PanelAudio {
  private ctx: AudioContext | null = null;
  private play: AudioWorkletNode | null = null;
  private cap: AudioWorkletNode | null = null;
  private src: MediaStreamAudioSourceNode | null = null;
  private stream: MediaStream | null = null;
  private starting: Promise<void> | null = null;
  private wantMic = false;
  private ducked = false;
  /** L'écho toujours annulé (à distance : on ne sait pas s'il y a un casque). */
  echo = false;
  private subs = new Set<Fn>();
  /** La crête du micro (0 à 1), à jour vingt fois par seconde. */
  micPeak = 0;
  /** La crête de ce qu'on entend. */
  outPeak = 0;
  volume = stored(VOL_KEY, (v) => (Number.isFinite(Number(v)) ? Math.min(100, Math.max(0, Number(v))) : null), 72);
  output: Output = stored<Output>(OUT_KEY, (v) => (v === 'casque' || v === 'hp' ? v : null), 'casque');
  /** Le micro : 'off' (pas demandé), 'on', 'denied', 'insecure' (pas de HTTPS). */
  mic: 'off' | 'on' | 'denied' | 'insecure' = 'off';
  /** Le bloc du micro, prêt à partir. */
  onMic: ((ab: ArrayBuffer) => void) | null = null;

  subscribe(f: Fn) {
    this.subs.add(f);
    return () => void this.subs.delete(f);
  }

  private changed() {
    this.subs.forEach((f) => f());
  }

  get running() {
    return this.ctx?.state === 'running';
  }

  /** Démarre le son (au premier geste) ; `mic` : avec le micro. */
  start(mic: boolean): Promise<void> {
    this.wantMic = this.wantMic || mic;
    if (this.ctx) {
      void this.ctx.resume();
      if (this.wantMic && !this.stream && this.mic === 'off') return this.openMic();
      return Promise.resolve();
    }
    if (!this.starting) this.starting = this.boot().finally(() => (this.starting = null));
    return this.starting;
  }

  private async boot() {
    let ctx: AudioContext;
    try {
      ctx = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
    } catch {
      ctx = new AudioContext({ latencyHint: 'interactive' });
    }
    this.ctx = ctx;
    await ctx.audioWorklet.addModule(location.pathname.startsWith('/l/') ? '/l/worklet.js' : '/worklet.js');
    const play = new AudioWorkletNode(ctx, 'ic-play', { numberOfInputs: 0, outputChannelCount: [2] });
    play.port.onmessage = (e) => {
      if (typeof e.data?.peak === 'number') this.outPeak = e.data.peak;
    };
    play.connect(ctx.destination);
    this.play = play;
    this.applyGain();
    void ctx.resume();
    ctx.onstatechange = () => this.changed();
    if (this.wantMic) await this.openMic();
    this.changed();
  }

  private async openMic() {
    const ctx = this.ctx;
    if (!ctx) return;
    if (!window.isSecureContext || !navigator.mediaDevices?.getUserMedia) {
      this.mic = 'insecure';
      this.changed();
      return;
    }
    const hp = this.output === 'hp';
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: hp || this.echo, noiseSuppression: true, autoGainControl: true, channelCount: 1 },
      });
      this.closeMic();
      this.stream = stream;
      const src = ctx.createMediaStreamSource(stream);
      const cap = this.cap ?? new AudioWorkletNode(ctx, 'ic-capture', { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1] });
      if (!this.cap) {
        cap.port.onmessage = (e) => {
          const d = e.data;
          if (d instanceof ArrayBuffer) this.onMic?.(d);
          else if (typeof d?.peak === 'number') this.micPeak = d.peak;
        };
        // Branché sur la sortie (muet) pour être tiré par le contexte.
        const mute = ctx.createGain();
        mute.gain.value = 0;
        cap.connect(mute).connect(ctx.destination);
        this.cap = cap;
      }
      src.connect(cap);
      this.src = src;
      this.mic = 'on';
    } catch {
      this.mic = 'denied';
    }
    this.changed();
  }

  private closeMic() {
    this.src?.disconnect();
    this.src = null;
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = null;
    this.micPeak = 0;
  }

  /** Trois notes, pour vérifier son casque. */
  chime() {
    const ctx = this.ctx;
    if (!ctx) return;
    [523, 659, 784].forEach((f, i) => {
      const at = ctx.currentTime + 0.05 + i * 0.16;
      const o = ctx.createOscillator();
      const g = ctx.createGain();
      o.frequency.value = f;
      g.gain.setValueAtTime(0, at);
      g.gain.linearRampToValueAtTime(0.25, at + 0.02);
      g.gain.exponentialRampToValueAtTime(0.001, at + 0.5);
      o.connect(g).connect(ctx.destination);
      o.start(at);
      o.stop(at + 0.55);
    });
  }

  /** Le micro rendu au téléphone (le panel à distance se ferme). */
  release() {
    this.closeMic();
    this.mic = 'off';
    this.wantMic = false;
    this.changed();
  }

  /** Le son reçu du serveur : [2, PCM…]. */
  feed(ab: ArrayBuffer) {
    this.play?.port.postMessage(ab, [ab]);
  }

  private applyGain() {
    const g = (this.volume / 100) ** 2 * 2 * (this.ducked ? 0.25 : 1);
    this.play?.port.postMessage({ gain: g });
  }

  setVolume(v: number) {
    this.volume = Math.min(100, Math.max(0, Math.round(v)));
    keep(VOL_KEY, String(this.volume));
    this.applyGain();
    this.changed();
  }

  /** Casque, ou haut-parleur (annulation d'écho, son baissé quand on parle). */
  setOutput(o: Output) {
    if (o === this.output) return;
    this.output = o;
    keep(OUT_KEY, o);
    this.applyGain();
    if (this.stream) void this.openMic();
    this.changed();
  }

  /** On parle : en haut-parleur, le son baisse. */
  setTalking(on: boolean) {
    const d = on && this.output === 'hp';
    if (d !== this.ducked) {
      this.ducked = d;
      this.applyGain();
    }
  }
}

export const audio = new PanelAudio();
