import { useEffect, useState } from 'react';

/** L'écran est-il celui d'un téléphone ? */
export function useNarrow(): boolean {
  const q = '(max-width: 760px)';
  const [n, setN] = useState(() => matchMedia(q).matches);
  useEffect(() => {
    const m = matchMedia(q);
    const on = () => setN(m.matches);
    m.addEventListener('change', on);
    return () => m.removeEventListener('change', on);
  }, []);
  return n;
}
