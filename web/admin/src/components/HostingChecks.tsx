import { useState } from 'preact/hooks';
import { type HostingReport, useApi } from '../api';
import { copyText } from './LinkList';

function results(r: HostingReport) {
  return {
    Processing: r.gallery_only ? 'Gallery only' : 'Indexing and analysis enabled',
    DNS: r.resolves === null ? 'No public domain configured.' : r.resolves ? 'Resolved on this server.'
      : 'Lookup failed. Check the domain, DNS records and server resolver.',
    'Guest port': r.listening ? 'Accepting local connections.' : 'Unreachable locally. Check the guest listener and port.',
    'Photo folder': r.readable ? 'Readable.' : 'Cannot read the folder. Check the mount and folder permissions.',
    Originals: r.unavailable ? r.unavailable + ' unavailable among the first ' + r.checked + '. Check filenames, mounts and permissions.'
      : r.checked ? 'First ' + r.checked + ' opened.' : 'No indexed photos to check.',
    'Data folder': r.writable ? 'Write succeeded.' : 'Write failed. Check for a read-only mount, permissions or a full disk.',
    'Upload space': r.low_space === null ? 'Unknown. Check free space on the data volume.'
      : r.low_space ? 'Less than 2 GiB free. Free up disk space to resume uploads.' : 'At least 2 GiB free.',
    'Public access': 'Unverified. Open the guest link on mobile data. If it fails, check the firewall, proxy or tunnel.',
  };
}

export function HostingChecks({ id }: { id: number }) {
  const api = useApi();
  const [report, setReport] = useState<HostingReport>();
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  async function run() {
    setBusy(true);
    setNotice('');
    setReport(undefined);
    try {
      setReport(await api.diagnostics(id));
    } catch {
      setNotice('Could not reach diagnostics. Check the dashboard connection and try again.');
    } finally {
      setBusy(false);
    }
  }

  const rows = report && Object.entries(results(report));
  async function copy() {
    const text = rows?.map(([label, value]) => label + ' — ' + value).join('\n');
    if (text) setNotice(await copyText(text) ? 'Report copied without addresses or paths.' : 'Clipboard unavailable.');
  }

  return (
    <details class="guest-check share-tool">
      <summary>Gallery and upload diagnostics</summary>
      {report && rows && <>
        <dl>
          <dt>Dashboard</dt><dd>{location.origin}/admin/</dd>
          <dt>Guest port</dt><dd>{report.guest_port}</dd>
          {report.domain && <><dt>Domain</dt><dd>{report.domain}</dd></>}
          <dt>Photos</dt><dd>{report.photo_dir}</dd>
          <dt>Data</dt><dd>{report.data_dir}</dd>
          {report.host_photos && <><dt>Host photos</dt><dd>{report.host_photos} → /photos</dd></>}
          {report.host_data && <><dt>Host data</dt><dd>{report.host_data} → /data</dd></>}
        </dl>
        <details class="share-details">
          <summary>Check Docker mounts on the host</summary>
          <p>Relative paths start in the Compose folder. Run this there to see the actual mounts.</p>
          <pre>{'docker inspect --format \'{{range .Mounts}}{{println .Source "→" .Destination}}{{end}}\' "$(docker compose ps -q photofinder)"'}</pre>
        </details>
        <dl>{rows.map(([label, value]) => <><dt>{label}</dt><dd>{value}</dd></>)}</dl>
      </>}
      <div class="actions">
        <button class="btn" disabled={busy} onClick={run}>{busy ? 'Checking…' : report ? 'Run again' : 'Run checks'}</button>
        {report && <button class="btn" onClick={copy}>Copy report without paths</button>}
        <span role="status">{notice}</span>
      </div>
    </details>
  );
}
