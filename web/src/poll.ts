// Une lecture qui se refait toute seule (`ms` après la fin de la précédente), rien tant que
// l'onglet est caché ; pas de nouveau rendu quand la réponse n'a pas changé.
import { useEffect, useRef, useState } from 'react';
import { api } from './api';

export function usePoll<T>(path: string | null, ms: number): [T | null, () => void] {
  const [v, setV] = useState<T | null>(null);
  const last = useRef('');
  const [n, setN] = useState(0);
  useEffect(() => {
    if (!path) return;
    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const run = async () => {
      if (!document.hidden) {
        try {
          const r = await api<T>('GET', path);
          const s = JSON.stringify(r);
          if (!gone && s !== last.current) {
            last.current = s;
            setV(r);
          }
        } catch {
          /* la prochaine fois */
        }
      }
      if (!gone) timer = setTimeout(() => void run(), ms);
    };
    void run();
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [path, ms, n]);
  return [v, () => setN((x) => x + 1)];
}
