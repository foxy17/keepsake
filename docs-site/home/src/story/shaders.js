import { COLS, ROWS } from './photos.js';

export const vertexShader = `
attribute vec2 aTile; attribute vec4 aCrop; attribute vec2 aLook; attribute vec4 aBox;
varying vec4 vBox;
uniform float uTime;
varying vec2 vUv; varying vec2 vTile; varying vec4 vCrop; varying float vDim; varying float vShade;
void main() {
  vBox = aBox; vUv = uv; vTile = aTile; vCrop = aCrop; vDim = aLook.x;
  vec3 p = position;
  float bend = aLook.y * (.75 + .25 * sin(uTime * 1.1 + aCrop.w * 6.283));
  p.z += bend * (p.x * p.x * 1.1 + p.x * p.y * .5);
  vShade = 1. + bend * (p.x * .55 + p.y * .2);
  gl_Position = projectionMatrix * modelViewMatrix * instanceMatrix * vec4(p, 1.);
}`;

export const fragmentShader = `
uniform sampler2D uAtlas; uniform vec3 uField; uniform float uScan;
varying vec4 vBox;
varying vec2 vUv; varying vec2 vTile; varying vec4 vCrop; varying float vDim; varying float vShade;
void main() {
  vec3 paper = vec3(1., .985, .95);
  vec2 inset = vec2(.05, .0385);
  vec2 q = (vUv - inset) / (1. - 2. * inset);
  vec2 c = (q - .5) / vCrop.x + .5 + vCrop.yz;
  vec2 cell = vec2(${COLS}., ${ROWS}.);
  vec2 at = (vTile + clamp(c, .006, .994)) / cell;
  vec3 photo = texture2D(uAtlas, at).rgb;
  vec2 edge = fwidth(q);
  // The detector's box, drawn as a constant-width line around the matched face.
  if (vBox.z > 0. && uScan > 0.) {
    vec2 far = (abs(q - vBox.xy) - vBox.zw * mix(1.5, 1., uScan)) / edge;
    photo = mix(photo, vec3(1., .875, .553), (1. - smoothstep(1.6, 2.6, abs(max(far.x, far.y)))) * uScan);
  }
  vec2 m = smoothstep(vec2(0.), edge, q) * smoothstep(vec2(0.), edge, 1. - q);
  vec3 col = gl_FrontFacing ? mix(paper, photo, m.x * m.y) : paper * .9;
  gl_FragColor = vec4(mix(col * clamp(vShade, .6, 1.12), uField, vDim), 1.);
}`;
