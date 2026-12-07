import type { GlobalSettings } from '@photofinder/shared';

export interface ExtraModelsProps {
  settings: GlobalSettings;
  onChange: (settings: GlobalSettings) => void;
}

/** Settings: switch the extra models (eyes, quality, smile) on or off, with download progress. Not built yet. */
export function ExtraModels(_props: ExtraModelsProps) {
  return null;
}
