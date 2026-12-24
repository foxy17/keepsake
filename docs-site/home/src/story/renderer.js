import { writePose } from './matrix.js';
import { fragmentShader, vertexShader } from './shaders.js';

const SEGMENTS = 8; // enough for a print to bend smoothly
const UNIFORMS = ['uProjection', 'uView', 'uTime', 'uField', 'uScan'];

// Floats per print, in the order they sit in the buffer. A mat4x3 takes four attribute slots.
const ATTRIBUTES = [
  { name: 'aPose', size: 3, slots: 4 },
  { name: 'aTile', size: 2, slots: 1 },
  { name: 'aCrop', size: 4, slots: 1 },
  { name: 'aBox', size: 4, slots: 1 },
  { name: 'aLook', size: 2, slots: 1 },
];
const TILE = 12;
const CROP = 14;
const BOX = 18;
const LOOK = 22;
const STRIDE = 24;

/** Draws every print in one WebGL call. Throws when the browser has no WebGL 2. */
export function createRenderer(canvas, prints, atlas) {
  const gl = canvas.getContext('webgl2', { powerPreference: 'high-performance' });
  if (!gl) throw new Error('WebGL 2 is not available');

  const program = createProgram(gl);
  gl.useProgram(program);
  gl.enable(gl.DEPTH_TEST);
  gl.depthFunc(gl.LEQUAL);
  const at = Object.fromEntries(UNIFORMS.map((name) => [name, gl.getUniformLocation(program, name)]));

  const indexCount = createSheet(gl, program);
  const data = new Float32Array(prints.length * STRIDE);
  prints.forEach(({ tile, crop }, i) => {
    data.set(tile, i * STRIDE + TILE);
    data.set(crop, i * STRIDE + CROP);
  });
  createInstances(gl, program, data);
  let texture = createTexture(gl, atlas);

  return {
    setFace(i, [x, y, width, height]) {
      data.set([x + width / 2, 1 - y - height / 2, width / 2, height / 2], i * STRIDE + BOX);
    },
    setPose(i, pose) {
      writePose(data, i * STRIDE, pose);
    },
    setLook(i, dim, bend) {
      data[i * STRIDE + LOOK] = dim;
      data[i * STRIDE + LOOK + 1] = bend;
    },
    setPhotos(image) {
      gl.deleteTexture(texture);
      texture = createTexture(gl, image);
    },
    resize(width, height, pixelRatio) {
      canvas.width = Math.floor(width * pixelRatio);
      canvas.height = Math.floor(height * pixelRatio);
      gl.viewport(0, 0, canvas.width, canvas.height);
    },
    draw({ projection, view, time, field, scan }) {
      gl.uniformMatrix4fv(at.uProjection, false, projection);
      gl.uniformMatrix4fv(at.uView, false, view);
      gl.uniform1f(at.uTime, time);
      gl.uniform3fv(at.uField, field);
      gl.uniform1f(at.uScan, scan);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, data);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.drawElementsInstanced(gl.TRIANGLES, indexCount, gl.UNSIGNED_SHORT, 0, prints.length);
    },
    destroy() {
      gl.getExtension('WEBGL_lose_context')?.loseContext();
    },
  };
}

function createProgram(gl) {
  const program = gl.createProgram();
  for (const [type, source] of [
    [gl.VERTEX_SHADER, vertexShader],
    [gl.FRAGMENT_SHADER, fragmentShader],
  ]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    throw new Error(`The print shader failed: ${gl.getProgramInfoLog(program)}`);
  }
  return program;
}

/** One flat grid that all prints share. Returns how many indices draw it. */
function createSheet(gl, program) {
  const corners = [];
  const indices = [];
  const across = SEGMENTS + 1;
  for (let row = 0; row <= SEGMENTS; row++) {
    for (let column = 0; column <= SEGMENTS; column++) {
      corners.push(column / SEGMENTS, 1 - row / SEGMENTS);
      if (row === SEGMENTS || column === SEGMENTS) continue;
      const topLeft = row * across + column;
      const bottomLeft = topLeft + across;
      indices.push(topLeft, bottomLeft, topLeft + 1, bottomLeft, bottomLeft + 1, topLeft + 1);
    }
  }
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(indices), gl.STATIC_DRAW);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(corners), gl.STATIC_DRAW);
  const location = gl.getAttribLocation(program, 'aCorner');
  gl.enableVertexAttribArray(location);
  gl.vertexAttribPointer(location, 2, gl.FLOAT, false, 0, 0);
  return indices.length;
}

/** Leaves the instance buffer bound, so `draw` can refill it. */
function createInstances(gl, program, data) {
  const { BYTES_PER_ELEMENT } = data;
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
  let offset = 0;
  for (const { name, size, slots } of ATTRIBUTES) {
    const first = gl.getAttribLocation(program, name);
    for (let location = first; location < first + slots; location++) {
      gl.enableVertexAttribArray(location);
      gl.vertexAttribPointer(location, size, gl.FLOAT, false, STRIDE * BYTES_PER_ELEMENT, offset * BYTES_PER_ELEMENT);
      gl.vertexAttribDivisor(location, 1);
      offset += size;
    }
  }
}

function createTexture(gl, image) {
  const texture = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
  gl.generateMipmap(gl.TEXTURE_2D);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
  const anisotropy = gl.getExtension('EXT_texture_filter_anisotropic');
  if (anisotropy) {
    const most = gl.getParameter(anisotropy.MAX_TEXTURE_MAX_ANISOTROPY_EXT);
    gl.texParameterf(gl.TEXTURE_2D, anisotropy.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(4, most));
  }
  return texture;
}
