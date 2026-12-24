// Matrices are column-major, the order WebGL reads them in.

export function perspective(fieldOfView, aspect, near, far) {
  const scale = 1 / Math.tan((fieldOfView * Math.PI) / 360);
  const depth = near - far;
  // prettier-ignore
  return [
    scale / aspect, 0, 0, 0,
    0, scale, 0, 0,
    0, 0, (far + near) / depth, -1,
    0, 0, (2 * far * near) / depth, 0,
  ];
}

/** A camera at `eye`, turned to face the centre of the scene. */
export function lookAtCentre(eye) {
  const back = normalize(eye);
  const right = normalize([back[2], 0, -back[0]]);
  const up = cross(back, right);
  // prettier-ignore
  return [
    right[0], up[0], back[0], 0,
    right[1], up[1], back[1], 0,
    right[2], up[2], back[2], 0,
    -dot(right, eye), -dot(up, eye), -dot(back, eye), 1,
  ];
}

/** Writes rotation, scale and position as four columns of three. */
export function writePose(out, offset, { x, y, z, rx, ry, rz, scale }) {
  const [sinX, cosX, sinY, cosY] = [Math.sin(rx), Math.cos(rx), Math.sin(ry), Math.cos(ry)];
  const [sinZ, cosZ] = [Math.sin(rz), Math.cos(rz)];
  out[offset] = scale * cosY * cosZ;
  out[offset + 1] = scale * (cosX * sinZ + sinX * sinY * cosZ);
  out[offset + 2] = scale * (sinX * sinZ - cosX * sinY * cosZ);
  out[offset + 3] = -scale * cosY * sinZ;
  out[offset + 4] = scale * (cosX * cosZ - sinX * sinY * sinZ);
  out[offset + 5] = scale * (sinX * cosZ + cosX * sinY * sinZ);
  out[offset + 6] = scale * sinY;
  out[offset + 7] = -scale * sinX * cosY;
  out[offset + 8] = scale * cosX * cosY;
  out[offset + 9] = x;
  out[offset + 10] = y;
  out[offset + 11] = z;
}

const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const normalize = (v) => v.map((part) => part / Math.hypot(...v));
