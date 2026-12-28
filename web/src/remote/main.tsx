// Un panel à distance (/l/<son adresse>) : le même qu'en régie, sans compte ni appli.
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '@strata/ui/styles.css';
import '../intercom.css';
import './remote.css';
import { Toasts, installTooltips } from '@strata/ui';
import { Remote } from './Remote';

installTooltips();

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <Remote />
    <Toasts />
  </StrictMode>,
);
