import '@astryxdesign/theme-neutral/fonts.css';
import '@astryxdesign/core/reset.css';
import '@astryxdesign/core/astryx.css';
import {StrictMode} from 'react';
import {createRoot} from 'react-dom/client';
import {Theme} from '@astryxdesign/core/theme';
import {themes, defaultThemeSlug} from './astryx-themes';
import App from './App';
import Osd from './Osd';

// The cross-platform app opens a second tiny window for the DPI badge.
const isOsd = (window as unknown as {__RAZERLITE_OSD__?: boolean}).__RAZERLITE_OSD__ === true;

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <Theme theme={themes[defaultThemeSlug as keyof typeof themes]} mode="dark">
      {isOsd ? <Osd /> : <App />}
    </Theme>
  </StrictMode>,
);
