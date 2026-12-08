// Le bouton parler : un appui court verrouille (un autre appui court le relâche), un appui long
// parle tant qu'on tient. Le premier appui démarre aussi le son du navigateur (micro compris).
import { useRef, type ReactNode } from 'react';
import { audio } from './audio';
import { press } from './session';

/** Au-delà, l'appui est momentané. */
const LONG = 400;

export function PressButton({ on, disabled, className, onStart, onStop, children, title }: { on: boolean; disabled?: boolean; className?: string; onStart: () => void; onStop: () => void; children: ReactNode; title?: string }) {
  const at = useRef<number | null>(null);
  const end = () => {
    const t = at.current;
    if (t === null) return;
    at.current = null;
    press(false);
    if (performance.now() - t >= LONG) onStop();
  };
  return (
    <button
      type="button"
      className={className}
      disabled={disabled}
      title={title}
      onContextMenu={(e) => e.preventDefault()}
      onPointerDown={(e) => {
        if (disabled || e.button > 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        void audio.start(true);
        if (on) {
          onStop();
          return;
        }
        at.current = performance.now();
        press(true);
        onStart();
      }}
      onPointerUp={end}
      onPointerCancel={end}
      onLostPointerCapture={end}
    >
      {children}
    </button>
  );
}
