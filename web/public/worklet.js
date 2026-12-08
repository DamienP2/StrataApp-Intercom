// Le son du panel, hors du fil de la page (AudioWorklet).
// - « ic-capture » : le micro en blocs de 10 ms à 48 kHz, prêts à partir : [1, PCM 16 bits LE…],
//   et sa crête (pour le vumètre), une vingtaine de fois par seconde.
// - « ic-play » : le haut-parleur, avec son tampon de gigue. Il se remplit jusqu'à la cible avant
//   de jouer ; vide, il joue du silence, se réamorce et monte sa cible de 10 ms (150 ms au plus) ;
//   trop plein (cible + 60 ms), il jette le plus ancien ; dix secondes sans manque, la cible
//   redescend de 10 ms (20 ms au moins).
// Un contexte qui n'est pas à 48 kHz (certains téléphones) : rééchantillonné ici, linéairement.
const RATE = 48000;
const FRAME = 480;

class Capture extends AudioWorkletProcessor {
  constructor() {
    super();
    // L'écart entre deux échantillons à 48 kHz, en échantillons du contexte.
    this.step = sampleRate / RATE;
    this.pos = 0;
    this.prev = 0;
    this.fresh();
    this.peak = 0;
    this.seen = 0;
  }

  fresh() {
    this.out = new ArrayBuffer(1 + FRAME * 2);
    this.view = new DataView(this.out);
    this.view.setUint8(0, 1);
    this.n = 0;
  }

  put(x) {
    const v = x > 1 ? 1 : x < -1 ? -1 : x;
    this.view.setInt16(1 + this.n * 2, Math.round(v * 32767), true);
    if (++this.n === FRAME) {
      this.port.postMessage(this.out, [this.out]);
      this.fresh();
    }
  }

  process(inputs) {
    const ch = inputs[0] && inputs[0][0];
    if (ch) {
      for (let i = 0; i < ch.length; i++) {
        const x = ch[i];
        const a = x < 0 ? -x : x;
        if (a > this.peak) this.peak = a;
        if (this.step === 1) {
          this.put(x);
        } else {
          // Les échantillons à 48 kHz qui tombent entre le précédent et celui-ci.
          while (this.pos < 1) {
            this.put(this.prev + (x - this.prev) * this.pos);
            this.pos += this.step;
          }
          this.pos -= 1;
          this.prev = x;
        }
      }
      this.seen += ch.length;
      if (this.seen >= sampleRate / 20) {
        this.port.postMessage({ peak: this.peak });
        this.peak = 0;
        this.seen = 0;
      }
    }
    return true;
  }
}

const RING = RATE * 2;
const MIN_TARGET = 2 * FRAME;
const MAX_TARGET = 15 * FRAME;
const OVER = 6 * FRAME;

class Play extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ring = new Float32Array(RING);
    this.r = 0;
    this.len = 0;
    this.target = 4 * FRAME;
    this.priming = true;
    this.calm = 0;
    this.gain = 1;
    this.g = 1;
    this.step = RATE / sampleRate;
    this.pos = 0;
    this.peak = 0;
    this.seen = 0;
    this.port.onmessage = (e) => {
      const d = e.data;
      if (d instanceof ArrayBuffer) this.push(d);
      else if (d && typeof d.gain === 'number') this.gain = d.gain;
    };
  }

  push(ab) {
    const v = new DataView(ab);
    const n = (ab.byteLength - 1) >> 1;
    for (let i = 0; i < n; i++) {
      if (this.len >= RING) break;
      this.ring[(this.r + this.len) % RING] = v.getInt16(1 + i * 2, true) / 32768;
      this.len++;
    }
    if (this.len > this.target + OVER) {
      const drop = this.len - this.target;
      this.r = (this.r + drop) % RING;
      this.len -= drop;
    }
  }

  process(_inputs, outputs) {
    const out = outputs[0];
    const L = out[0];
    const frames = L.length;
    L.fill(0);
    if (this.priming && this.len >= this.target) this.priming = false;
    if (!this.priming) {
      let under = false;
      for (let i = 0; i < frames; i++) {
        if (this.len < 2) {
          under = true;
          break;
        }
        const a = this.ring[this.r];
        const b = this.ring[(this.r + 1) % RING];
        this.g += (this.gain - this.g) * 0.002;
        const x = (a + (b - a) * this.pos) * this.g;
        L[i] = x;
        const m = x < 0 ? -x : x;
        if (m > this.peak) this.peak = m;
        this.pos += this.step;
        while (this.pos >= 1) {
          this.pos -= 1;
          this.r = (this.r + 1) % RING;
          this.len--;
        }
      }
      if (under) {
        this.priming = true;
        this.calm = 0;
        this.target = Math.min(this.target + FRAME, MAX_TARGET);
      } else {
        this.calm += frames;
        if (this.calm >= sampleRate * 10 && this.target > MIN_TARGET) {
          this.calm = 0;
          this.target -= FRAME;
        }
      }
    }
    for (let c = 1; c < out.length; c++) out[c].set(L);
    this.seen += frames;
    if (this.seen >= sampleRate / 20) {
      this.port.postMessage({ peak: this.peak, buffered: this.len / RATE });
      this.peak = 0;
      this.seen = 0;
    }
    return true;
  }
}

registerProcessor('ic-capture', Capture);
registerProcessor('ic-play', Play);
