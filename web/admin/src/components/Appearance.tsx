import type { Theme } from '@photofinder/shared';
import type { ComponentChildren } from 'preact';
import { dashboardTheme, THEME_NAMES } from '../lib/theme';
import './Appearance.css';

interface Props {
  scope: 'event' | 'dashboard';
  value: Theme;
  onChange: (theme: Theme) => void;
  disabled?: boolean;
  children?: ComponentChildren;
}

export function Appearance({ scope, value, onChange, disabled, children }: Props) {
  return (
    <section class="card" aria-labelledby="appearance-title">
      <h2 id="appearance-title">{scope === 'event' ? 'Guest appearance' : 'Dashboard appearance'}</h2>
      <p class="muted small">
        {scope === 'event' ? <>Guests see {THEME_NAMES[value]} when they open this event. <a href="#/settings">Dashboard theme</a> is {THEME_NAMES[dashboardTheme()]}.</> : 'Choose the dashboard theme for this browser.'}
      </p>
      <fieldset class="theme-options" aria-label={scope === 'event' ? 'Event theme' : 'Dashboard theme'} disabled={disabled}>
        {(Object.keys(THEME_NAMES) as Theme[]).map((theme) => (
          <label class="theme-option" key={theme}>
            <span class="theme-swatch" data-theme={theme} aria-hidden="true" />
            <span class="theme-name">
              <input type="radio" autoComplete="off" name={scope + '-theme'} value={theme} checked={value === theme} onChange={() => onChange(theme)} />
              {THEME_NAMES[theme]}
            </span>
          </label>
        ))}
      </fieldset>
      {children}
    </section>
  );
}
