/** Resolves once the picture is decoded, so drawing it never stalls a frame. */
export async function loadImage(url) {
  const image = new Image();
  image.src = url;
  await image.decode();
  return image;
}
