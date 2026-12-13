import qrcode from 'qrcode-generator';
import { useMemo } from 'preact/hooks';

const QUIET = 4; // modules of white border, as the QR spec asks

/** A QR matrix for `text` (UTF-8, medium error correction). */
function matrix(text: string): boolean[][] {
  const qr = qrcode(0, 'M');
  // The library's default byte mode takes one char per byte, so hand it UTF-8 bytes as chars.
  let bytes = '';
  for (const b of new TextEncoder().encode(text)) bytes += String.fromCharCode(b);
  qr.addData(bytes, 'Byte');
  qr.make();
  const n = qr.getModuleCount();
  return Array.from({ length: n }, (_, r) => Array.from({ length: n }, (_, c) => qr.isDark(r, c)));
}

/** A QR code as inline SVG that scales to its container. */
export function QrCode({ value, label }: { value: string; label?: string }) {
  const { path, size } = useMemo(() => {
    const m = matrix(value);
    let d = '';
    m.forEach((row, r) => row.forEach((dark, c) => dark && (d += `M${c + QUIET} ${r + QUIET}h1v1h-1z`)));
    return { path: d, size: m.length + QUIET * 2 };
  }, [value]);
  return (
    <svg
      class="qr"
      viewBox={`0 0 ${size} ${size}`}
      role="img"
      aria-label={label ?? 'QR code'}
      shape-rendering="crispEdges"
      xmlns="http://www.w3.org/2000/svg"
    >
      <rect width={size} height={size} fill="#fff" />
      <path d={path} fill="#000" />
    </svg>
  );
}

/** Render the QR code, for printing on table cards. */
export function qrCanvas(value: string, px = 1024): HTMLCanvasElement {
  const m = matrix(value);
  const size = m.length + QUIET * 2;
  const cell = Math.max(1, Math.floor(px / size));
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = cell * size;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Cannot draw QR code');
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = '#000';
  m.forEach((row, r) => row.forEach((dark, c) => dark && ctx.fillRect((c + QUIET) * cell, (r + QUIET) * cell, cell, cell)));
  return canvas;
}
