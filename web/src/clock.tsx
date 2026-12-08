// L'heure du serveur (dans son fuseau), à la seconde ; l'écart avec le navigateur est mesuré à
// l'ouverture (`now` de /api/me).
import { useEffect, useState } from 'react';

let offset = 0;

export function setServerNow(now: number) {
  offset = now - Date.now();
}

export function serverNow(): number {
  return Date.now() + offset;
}

export function useNow(ms = 1000): number {
  const [n, setN] = useState(serverNow());
  useEffect(() => {
    const id = setInterval(() => setN(serverNow()), ms);
    return () => clearInterval(id);
  }, [ms]);
  return n;
}

export function hms(t: number, tz?: string | null): string {
  try {
    return new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false, timeZone: tz || undefined }).format(t);
  } catch {
    return new Date(t).toLocaleTimeString('fr-FR', { hour12: false });
  }
}

/** Une durée en mm:ss. */
export function mmss(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
}

export function Clock({ tz }: { tz?: string | null }) {
  const now = useNow();
  return <span className="ic-clk">{hms(now, tz)}</span>;
}
