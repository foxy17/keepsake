import {
  DoubleSide,
  InstancedBufferAttribute,
  InstancedMesh,
  Object3D,
  PlaneGeometry,
  ShaderMaterial,
  Vector3,
} from 'three';
import { random } from './math.js';
import { CAST, COLS, CROWD, ROWS } from './photos.js';
import { fragmentShader, vertexShader } from './shaders.js';

const SEEDS_PER_PRINT = 6;

/** Cast photos appear once each, spread evenly among the crowd. */
export function createPrints(count) {
  const rand = random(11);
  const gap = Math.floor(count / CAST.length);

  return Array.from({ length: count }, (_, index) => {
    const isCast = index % gap === 0 && index / gap < CAST.length;
    const tile = isCast ? index / gap : CAST.length + ((index * 7 + Math.floor(index / 12) * 5) % CROWD);
    const zoom = isCast ? 1 : 1 + rand() * 0.45;
    const room = 0.5 - 0.5 / zoom;
    return {
      index,
      photo: isCast ? CAST[tile] : null,
      tile: [tile % COLS, ROWS - 1 - Math.floor(tile / COLS)],
      crop: [zoom, (rand() * 2 - 1) * room, (rand() * 2 - 1) * room, rand()],
      seeds: Array.from({ length: SEEDS_PER_PRINT }, rand),
      chosen: false,
      slot: 0,
      lift: 0,
    };
  });
}

/** Draws every print in one call. */
export function createPrintMesh(prints, texture) {
  const geometry = new PlaneGeometry(1, 1.3, 8, 8);
  const attribute = (name, size) => {
    const created = new InstancedBufferAttribute(new Float32Array(prints.length * size), size);
    geometry.setAttribute(name, created);
    return created;
  };
  const tiles = attribute('aTile', 2);
  const crops = attribute('aCrop', 4);
  const faces = attribute('aBox', 4);
  const looks = attribute('aLook', 2);
  prints.forEach(({ tile, crop }, i) => {
    tiles.setXY(i, ...tile);
    crops.setXYZW(i, ...crop);
  });

  const uniforms = {
    uAtlas: { value: texture },
    uField: { value: new Vector3() },
    uTime: { value: 0 },
    uScan: { value: 0 },
  };
  const material = new ShaderMaterial({ vertexShader, fragmentShader, uniforms, side: DoubleSide });
  const mesh = new InstancedMesh(geometry, material, prints.length);
  mesh.frustumCulled = false;
  const placer = new Object3D();

  return {
    mesh,
    uniforms,
    setFace(i, [x, y, width, height]) {
      faces.setXYZW(i, x + width / 2, 1 - y - height / 2, width / 2, height / 2);
      faces.needsUpdate = true;
    },
    setPose(i, pose) {
      placer.position.set(pose.x, pose.y, pose.z);
      placer.rotation.set(pose.rx, pose.ry, pose.rz);
      placer.scale.setScalar(Math.max(pose.scale, 0.0001));
      placer.updateMatrix();
      mesh.setMatrixAt(i, placer.matrix);
      mesh.instanceMatrix.needsUpdate = true;
    },
    setLook(i, dim, bend) {
      looks.setXY(i, dim, bend);
      looks.needsUpdate = true;
    },
    dispose() {
      mesh.dispose();
      geometry.dispose();
      material.dispose();
    },
  };
}
