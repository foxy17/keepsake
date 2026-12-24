/** Resolves once the picture is decoded and upright for WebGL, so drawing it never stalls a frame. */
export async function loadImage(url) {
  const image = new Image();
  image.src = url;
  await image.decode();
  return createImageBitmap(image, { imageOrientation: 'flipY' });
}
