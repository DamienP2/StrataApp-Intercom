// Strata Intercom : les panels d'ordres virtuels, derrière le Core.
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '@strata/ui/styles.css';
import './intercom.css';
import { ContextMenuHost, DialogHost, Toasts, installEscape, installTooltips } from '@strata/ui';
import { App } from './App';

installTooltips();
installEscape();

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
    <Toasts />
    <DialogHost />
    <ContextMenuHost />
  </StrictMode>,
);
