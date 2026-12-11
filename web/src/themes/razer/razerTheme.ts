import {defineTheme} from '@astryxdesign/core/theme';
import {neutralTheme} from '@astryxdesign/theme-neutral/built';

// Neutral, dark-first, with Razer green as the accent.
export const razerTheme = defineTheme({
  name: 'razer',
  extends: neutralTheme,
  tokens: {
    '--color-accent': ['#2B9A1A', '#44D62C'],
    '--color-accent-muted': ['#D3F5CC', '#1E3B19'],
    '--color-on-accent': ['#FFFFFF', '#0A0A0A'],
    '--color-text-accent': ['#23801A', '#5BE043'],
    '--color-icon-accent': ['#23801A', '#44D62C'],
    '--color-background-body': ['#F5F5F5', '#0E0E0E'],
    '--color-background-surface': ['#FFFFFF', '#161616'],
    '--color-background-card': ['#FFFFFF', '#1A1A1A'],
  },
});
