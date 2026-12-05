export const SELFIE_LONG_EDGE = 1280;
export const SELFIE_QUALITY = 0.9;

/** Scale (w, h) down so the long edge is at most `max`; never scales up. */
export function fitWithin(w: number, h: number, max: number): { w: number; h: number } {
  const long = Math.max(w, h);
  if (long <= max) return { w, h };
  const k = max / long;
  return { w: Math.round(w * k), h: Math.round(h * k) };
}

/** Draw a source onto a canvas no larger than SELFIE_LONG_EDGE and encode it as JPEG. */
export function drawToJpeg(src: CanvasImageSource, srcW: number, srcH: number): Promise<Blob> {
  const { w, h } = fitWithin(srcW, srcH, SELFIE_LONG_EDGE);
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d');
  if (!ctx) return Promise.reject(new Error('canvas unavailable'));
  ctx.drawImage(src, 0, 0, w, h);
  return new Promise((resolve, reject) => {
    canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('encode failed'))), 'image/jpeg', SELFIE_QUALITY);
  });
}

/** Grab the current camera frame as a JPEG. */
export function videoFrameToJpeg(video: HTMLVideoElement): Promise<Blob> {
  return drawToJpeg(video, video.videoWidth, video.videoHeight);
}

/** Decode any image the browser can read (EXIF orientation applied) and re-encode it as JPEG. */
export async function fileToJpeg(file: Blob): Promise<Blob> {
  if (typeof createImageBitmap === 'function') {
    try {
      const bmp = await createImageBitmap(file, { imageOrientation: 'from-image' });
      try {
        return await drawToJpeg(bmp, bmp.width, bmp.height);
      } finally {
        bmp.close();
      }
    } catch {
      // Fall through to <img>, which some browsers decode more formats with.
    }
  }
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    return await drawToJpeg(img, img.naturalWidth, img.naturalHeight);
  } finally {
    URL.revokeObjectURL(url);
  }
}
