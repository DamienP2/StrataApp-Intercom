// Le bouton parler : un appui court verrouille (un autre appui court le relâche), un appui long
// parle tant qu'on tient. Le premier appui démarre aussi le son du navigateur (micro compris).
// Au doigt, faire défiler la page depuis le bouton ne laisse jamais le micro ouvert.
import { useEffect, useRef, type ReactNode } from 'react';
import { audio } from './audio';
import { press } from './session';

/** Au-delà, l'appui est momentané. */
const LONG = 400;

export function PressButton({ on, disabled, className, onStart, onStop, children, title }: { on: boolean; disabled?: boolean; className?: string; onStart: () => void; onStop: () => void; children: ReactNode; title?: string }) {
  const at = useRef<number | null>(null);
  /** L'appui relâche un bouton verrouillé. */
  const off = useRef(false);
  const el = useRef<HTMLButtonElement>(null);
  // Tenu, le doigt peut bouger : la page ne défile plus (le navigateur couperait l'appui).
  useEffect(() => {
    const b = el.current;
    const hold = (e: TouchEvent) => {
      if (at.current !== null && performance.now() - at.current >= LONG) e.preventDefault();
    };
    b?.addEventListener('touchmove', hold, { passive: false });
    return () => b?.removeEventListener('touchmove', hold);
  }, []);
  const end = (cancelled: boolean) => {
    if (off.current) {
      off.current = false;
      if (!cancelled) onStop();
      return;
    }
    const t = at.current;
    if (t === null) return;
    at.current = null;
    press(false);
    if (cancelled || performance.now() - t >= LONG) onStop();
  };
  return (
    <button
      ref={el}
      type="button"
      className={className}
      disabled={disabled}
      title={title}
      onContextMenu={(e) => e.preventDefault()}
      onPointerDown={(e) => {
        if (disabled || e.button > 0) return;
        if (e.pointerType === 'mouse') e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        void audio.start(true);
        if (on) {
          off.current = true;
          return;
        }
        at.current = performance.now();
        press(true);
        onStart();
      }}
      onPointerUp={() => end(false)}
      onPointerCancel={() => end(true)}
      onLostPointerCapture={() => end(true)}
    >
      {children}
    </button>
  );
}
