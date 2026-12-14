import { Dialog } from '@photofinder/shared/navigation';
import { useEffect, useState } from 'preact/hooks';
import type { GuestApi } from '../api';
import { needsZip } from '../lib/selection';
import './DownloadHelp.css';

interface Props {
  ids: number[];
  estimate: GuestApi['downloadSize'];
}

function formatSize(bytes: number) {
  if (bytes < 1048576) return Math.max(1, Math.round(bytes / 1024)) + ' KB';
  return (bytes / 1048576).toFixed(1) + ' MB';
}

export function DownloadHelp({ ids, estimate }: Props) {
  const [selected, setSelected] = useState<number[] | null>(null);
  const zip = needsZip(selected?.length ?? 0);
  const [size, setSize] = useState<number | null>(null);
  useEffect(() => {
    if (!selected || !estimate || !selected.length || selected.length > 200) return;
    let active = true;
    estimate(selected).then((bytes) => { if (active) setSize(bytes); }, () => {});
    return () => { active = false; };
  }, [selected, estimate]);

  function close() {
    setSelected(null);
    setSize(null);
  }

  return (
    <>
      <button type="button" class="download-help" aria-label="Where did my photos go?" title="Where did my photos go?"
        onClick={() => setSelected(ids)}>
        <svg width="21" height="21" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
          <circle cx="12" cy="12" r="9" /><path stroke-linecap="round" d="M12 11v5m0-9v.3" />
        </svg>
      </button>
      {selected && (
        <Dialog sheet title="Where did my photos go?" onClose={close}>
          <div class="download-guide">
            <p>{zip ? 'Download saves your selection as one ZIP file.' : selected.length === 1 ? 'Download saves one image.' : 'Each photo downloads separately. Allow multiple downloads if your browser asks.'} Check your browser’s downloads or the folder you chose.</p>
            {size !== null && <p role="status"><strong>About {formatSize(size)}</strong> for {selected.length === 1 ? 'one photo' : selected.length + ' photos'}.</p>}
            <h3>iPhone or iPad</h3>
            <p>Open Files and look in Downloads. {zip && 'Tap the ZIP to extract it, then open the new folder. '}Select {selected.length > 1 ? 'your photos' : 'the image'} and use Share → Save to Photos if available.</p>
            <h3>Android</h3>
            <p>Open Downloads in Chrome or your Files app. {zip ? 'Tap the ZIP, choose Extract and open the folder.' : 'Tap a photo to open it.'}</p>
            <button type="button" class="btn btn-primary btn-block" onClick={close}>Got it</button>
          </div>
        </Dialog>
      )}
    </>
  );
}
