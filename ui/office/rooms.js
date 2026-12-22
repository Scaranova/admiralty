// The headquarters in 3D, built in code from layout.js: original low-poly geometry, colours per vertex.
// Everything that never moves is merged, so the whole building costs about a dozen draw calls.
import * as THREE from 'three';
import { WALL, solidParts } from './layout.js';

const C = {
  navy: '#24456b', navyDark: '#1a3350', white: '#eceee6', cream: '#ded8c6', teak: '#b98a5a', teakDark: '#8a6240', brass: '#c9a24a',
  steel: '#8b99a6', steelDark: '#566472', concrete: '#a9aeab', concreteDark: '#8a908e', carpet: '#35557c', red: '#b3443a', green: '#4d7c5f',
  leaf: '#4f8a56', leafDark: '#3c6f47', paper: '#f3ecd7', sea: '#5fa3bd', leather: '#7a4a34', lino: '#b9c7cb', plate: '#9aa5ab', hazard: '#d8a93a',
  screen: '#8fe3ff', lamp: '#ffe2a0', glass: '#bfe6f5',
};
const { PI, sin, cos, min, max } = Math;

// ---------- merging ----------
const shapes = {};
const shape = (key, make) => {
  if (!shapes[key]) { let g = make(); if (g.index) g = g.toNonIndexed(); g.computeVertexNormals(); shapes[key] = g; }
  return shapes[key];
};
const v = new THREE.Vector3(), n3 = new THREE.Matrix3(), local = new THREE.Matrix4(), q = new THREE.Quaternion(), e = new THREE.Euler();
const p3 = new THREE.Vector3(), s3 = new THREE.Vector3(), tint = new THREE.Color();

/** Collects coloured shapes into one geometry. Heights are given from the bottom of each shape. */
class Batch {
  constructor() { this.pos = []; this.nor = []; this.col = []; this.base = new THREE.Matrix4(); }
  at(x = 0, z = 0, yaw = 0, y = 0) { this.base.makeRotationY(yaw).setPosition(x, y, z); return this; }
  add(geo, color, x, y, z, sx, sy, sz, rx = 0, ry = 0, rz = 0) {
    local.compose(p3.set(x, y, z), q.setFromEuler(e.set(rx, ry, rz)), s3.set(sx, sy, sz)).premultiply(this.base);
    n3.getNormalMatrix(local);
    const { position, normal } = geo.attributes;
    tint.set(color);
    for (let i = 0; i < position.count; i++) {
      v.fromBufferAttribute(position, i).applyMatrix4(local); this.pos.push(v.x, v.y, v.z);
      v.fromBufferAttribute(normal, i).applyMatrix3(n3).normalize(); this.nor.push(v.x, v.y, v.z);
      this.col.push(tint.r, tint.g, tint.b);
    }
    return this;
  }
  box(color, x, y, z, w, h, d, ry = 0, rx = 0, rz = 0) {
    return this.add(shape('box', () => new THREE.BoxGeometry(1, 1, 1)), color, x, y + h / 2, z, w, h, d, rx, ry, rz);
  }
  cyl(color, x, y, z, r, h, top = 1, sides = 10, rx = 0, rz = 0) {
    return this.add(shape(`cyl${top}/${sides}`, () => new THREE.CylinderGeometry(top, 1, 1, sides)), color, x, y + h / 2, z, r, h, r, rx, 0, rz);
  }
  ball(color, x, y, z, r, ry = r) { return this.add(shape('ball', () => new THREE.IcosahedronGeometry(1, 1)), color, x, y, z, r, ry, r); }
  ring(color, x, y, z, r, tube, rx = 0, ry = 0) {
    return this.add(shape(`ring${(tube / r).toFixed(2)}`, () => new THREE.TorusGeometry(1, tube / r, 6, 18)), color, x, y, z, r, r, r, rx, ry);
  }
  disc(color, x, y, z, r, rx = -PI / 2, ry = 0) { return this.add(shape('disc', () => new THREE.CircleGeometry(1, 18)), color, x, y, z, r, r, 1, rx, ry); }
  flat(color, x0, z0, x1, z1, y = 0) {
    return this.add(shape('quad', () => new THREE.PlaneGeometry(1, 1)), color, (x0 + x1) / 2, y, (z0 + z1) / 2, x1 - x0, z1 - z0, 1, -PI / 2);
  }
  geometry() {
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.Float32BufferAttribute(this.pos, 3));
    g.setAttribute('normal', new THREE.Float32BufferAttribute(this.nor, 3));
    g.setAttribute('color', new THREE.Float32BufferAttribute(this.col, 3));
    g.computeBoundingSphere();
    return g;
  }
}

// The same planks and leaves at each visit: a fixed series instead of Math.random().
let seed = 7;
const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
const shade = (color, k) => '#' + tint.set(color).multiplyScalar(k).getHexString();
const jitter = (color, by = 0.12) => shade(color, 1 - by / 2 + rnd() * by);

// ---------- floors ----------
function planks(b, r, color, width = 0.42, length = 3.2) {
  for (let z = r.z0, k = 0; z < r.z1 - 1e-6; z += width, k++)
    for (let x = r.x0 - (k % 3) * length / 3; x < r.x1; x += length)
      if (x + length > r.x0) b.flat(jitter(color, 0.2), max(x, r.x0), z, min(x + length, r.x1), min(z + width, r.z1));
}
function tiles(b, r, color, size = 1, by = 0.06) {
  for (let z = r.z0; z < r.z1 - 1e-6; z += size) for (let x = r.x0; x < r.x1 - 1e-6; x += size)
    b.flat(jitter(color, by), x, z, min(x + size, r.x1), min(z + size, r.z1));
}
function rug(b, x, z, w, d, color, trim) {
  b.flat(trim, x - w / 2, z - d / 2, x + w / 2, z + d / 2, 0.012);
  b.flat(color, x - w / 2 + 0.14, z - d / 2 + 0.14, x + w / 2 - 0.14, z + d / 2 - 0.14, 0.02);
}
function anchor(b, x, z, s, color) {                        // inlaid in the floor
  b.at(x, z, 0, 0.026);
  const bar = (dx, dz, w, d, ry = 0) => b.box(color, dx * s, 0, dz * s, w * s, 0.006, d * s, ry);
  bar(0, 0, 0.13, 1.5); bar(0, -0.45, 0.8, 0.12);
  b.ring(color, 0, 0, -0.9 * s, 0.17 * s, 0.05 * s, PI / 2);
  for (const k of [-1, 1]) { bar(k * 0.27, 0.68, 0.62, 0.13, k * 0.45); bar(k * 0.6, 0.4, 0.13, 0.42, k * 0.25); }
  b.at();
}

// ---------- furniture: origin on the floor at its centre, front towards +Z ----------
const chair = (b, color = C.navy) => {
  b.cyl(C.steelDark, 0, 0, 0, 0.2, 0.05, 1, 5); b.cyl(C.steel, 0, 0.05, 0, 0.035, 0.32, 1, 6);
  b.box(color, 0, 0.36, 0, 0.44, 0.06, 0.44); b.box(color, 0, 0.5, -0.21, 0.4, 0.36, 0.05); b.box(C.steel, 0, 0.4, -0.22, 0.06, 0.14, 0.03);
};
const FURNITURE = {
  desk(b) {
    b.box(C.teak, 0, 0.7, 0, 1.6, 0.05, 0.75);
    b.box(C.teakDark, -0.74, 0, 0, 0.06, 0.7, 0.66); b.box(C.teakDark, 0.6, 0, 0, 0.34, 0.7, 0.62);
    b.box(C.steelDark, -0.42, 0.75, 0.12, 0.2, 0.02, 0.16); b.box(C.steelDark, -0.42, 0.77, 0.14, 0.04, 0.12, 0.03);
    b.box(C.navyDark, -0.42, 0.86, 0.14, 0.56, 0.34, 0.035, 0.25);
    b.box(C.steel, 0, 0.75, -0.18, 0.42, 0.018, 0.15);                                      // keyboard
    b.box(C.paper, 0.42, 0.75, -0.12, 0.22, 0.03, 0.3, 0.2); b.cyl(C.white, 0.24, 0.75, 0.14, 0.04, 0.09, 1, 8);
    b.cyl(C.brass, 0.62, 0.75, 0.2, 0.08, 0.02); b.cyl(C.brass, 0.62, 0.77, 0.2, 0.012, 0.3, 1, 5);
  },
  chair: b => chair(b),
  reviewTable(b, glow) {
    b.box(C.white, 0, 0.7, 0, 3.6, 0.05, 1.1); b.box(C.navy, 0, 0, 0.38, 3.4, 0.7, 0.05);
    for (const x of [-1.7, 1.7]) b.box(C.steelDark, x, 0, 0, 0.06, 0.7, 0.9);
    for (const x of [-1.15, 0, 1.15]) {
      b.box(C.paper, x, 0.75, 0.02, 0.62, 0.008, 0.42, 0.08); b.box(C.red, x + 0.22, 0.758, -0.1, 0.16, 0.006, 0.05, 0.08);
      b.cyl(C.brass, x + 0.5, 0.75, 0.32, 0.07, 0.02); b.cyl(C.brass, x + 0.5, 0.77, 0.32, 0.012, 0.32, 1, 5);
      glow.cyl(C.lamp, x + 0.5, 1.06, 0.3, 0.11, 0.1, 0.5, 8);
    }
  },
  counter(b, glow) {
    b.box(C.navy, 0, 0, 0, 4.4, 0.98, 0.6); b.box(C.teak, 0, 0.98, 0, 4.6, 0.07, 0.75); b.box(C.brass, 0, 0.16, 0.31, 4.3, 0.04, 0.02);
    b.box(C.brass, 0, 0.82, 0.31, 4.3, 0.04, 0.02); b.ring(C.white, 0, 0.5, 0.32, 0.2, 0.05); b.cyl(C.brass, 1.2, 1.05, 0.1, 0.09, 0.06, 0.3, 8);
    b.box(C.paper, -0.6, 1.05, 0, 0.5, 0.03, 0.35, 0.1);
    for (const x of [-1.9, 1.9]) { b.cyl(C.brass, x, 1.05, 0, 0.03, 0.3, 1, 6); glow.ball(C.lamp, x, 1.44, 0, 0.13); }
  },
  chartTable(b, glow) {
    b.box(C.teakDark, 0, 0, 0, 2.9, 0.72, 1.4); b.box(C.teak, 0, 0.72, 0, 3.4, 0.1, 1.9); b.box(C.sea, 0, 0.82, 0, 3.1, 0.02, 1.6);
    for (const [x, z, w, d, r] of [[-1.1, -0.4, 0.6, 0.4, 0.3], [-0.8, 0.4, 0.35, 0.5, -0.4], [0.9, 0.45, 0.8, 0.35, 0.2], [1.2, -0.45, 0.3, 0.3, 0.7]])
      { b.box(C.green, x, 0.84, z, w, 0.04, d, r); b.box(C.cream, x, 0.84, z, w * 1.25, 0.012, d * 1.25, r); }
    for (const [x, z, r, c] of [[0.1, -0.2, 0.5, C.steelDark], [0.4, 0.05, 0.5, C.steelDark], [-0.25, 0.1, 0.5, C.steelDark], [0.1, 0.5, -0.8, C.red]])
      { b.box(c, x, 0.84, z, 0.3, 0.06, 0.08, r); b.box(c, x, 0.9, z, 0.09, 0.06, 0.05, r); }
    for (const x of [-1.6, 1.6]) glow.box(C.lamp, x, 0.825, 0, 0.05, 0.012, 1.7);
  },
  console(b, glow) {
    b.box(C.steelDark, 0, 0, 0, 0.8, 0.75, 1.5); b.box(C.navyDark, -0.18, 0.75, 0, 0.44, 0.75, 1.5);
    for (const z of [-0.42, 0.42]) { glow.disc('#7fe0a8', 0.045, 1.14, z, 0.24, 0, PI / 2); b.ring(C.steel, 0.045, 1.14, z, 0.25, 0.025, 0, PI / 2); }
    for (let i = 0; i < 6; i++) glow.box(i % 3 ? C.lamp : '#ff8d6b', 0.15 + (i % 2) * 0.14, 0.752, -0.55 + i * 0.22, 0.06, 0.02, 0.06);
  },
  board(b) {
    for (const x of [-2.7, 2.7]) { b.box(C.steelDark, x, 0, 0, 0.09, 3.0, 0.09); b.box(C.steelDark, x, 0, 0, 0.12, 0.06, 0.5); }
    b.box(C.teakDark, 0, 0.62, 0, 5.8, 2.42, 0.08);
  },
  meetingTable(b) {
    b.cyl(C.steelDark, 0, 0, 0, 0.4, 0.05, 1, 12); b.cyl(C.steel, 0, 0.05, 0, 0.09, 0.65, 1, 8); b.cyl(C.teak, 0, 0.7, 0, 0.85, 0.05, 1, 20);
  },
  shelf(b) {
    b.box(C.teakDark, 0, 0, 0, 3.6, 0.1, 0.55);
    for (const x of [-1.77, -0.6, 0.6, 1.77]) b.box(C.teakDark, x, 0, 0, 0.06, 1.7, 0.55);
    for (const y of [0.55, 1.1, 1.66]) b.box(C.teak, 0, y, 0, 3.6, 0.05, 0.55);
    for (const y of [0.1, 0.6, 1.15]) for (let x = -1.66; x < 1.6; x += 0.13)
      if (Math.abs(Math.abs(x) - 0.6) > 0.1 && rnd() > 0.12)
        b.box([C.navy, C.red, C.green, C.cream, C.brass, C.steel][(rnd() * 6) | 0], x, y, 0, 0.11, 0.3 + rnd() * 0.12, 0.42);
  },
  sofa: b => seatBlock(b, 2.3), armchair: b => seatBlock(b, 0.95),
  coffeeTable(b) {
    b.box(C.teak, 0, 0.36, 0, 1.3, 0.05, 0.8);
    for (const x of [-0.55, 0.55]) for (const z of [-0.3, 0.3]) b.box(C.teakDark, x, 0, z, 0.06, 0.36, 0.06);
    b.cyl(C.white, 0.2, 0.41, 0.1, 0.1, 0.12, 0.8, 8); b.cyl(C.white, -0.15, 0.41, -0.12, 0.05, 0.07, 1.2, 8); b.box(C.navy, -0.4, 0.41, 0.15, 0.24, 0.03, 0.32, 0.3);
  },
  bar(b, glow) {
    b.box(C.teakDark, 0, 0, 0, 3.2, 1, 0.6); b.box(C.white, 0, 1, 0, 3.3, 0.05, 0.72);
    b.box(C.steel, -1.1, 1.05, 0, 0.42, 0.42, 0.36); glow.box('#ff9d6b', -1.1, 1.36, -0.185, 0.1, 0.04, 0.01);
    for (let i = 0; i < 5; i++) b.cyl(C.white, -0.5 + i * 0.16, 1.05, -0.12, 0.05, 0.09, 1.15, 8);
    b.box(C.brass, 1, 1.05, 0, 0.6, 0.03, 0.4); for (const x of [0.85, 1.0, 1.15]) b.ball(C.cream, x, 1.12, 0, 0.07);
  },
  plant(b) {
    b.cyl(C.white, 0, 0, 0, 0.2, 0.36, 1.25, 8);
    for (let i = 0; i < 7; i++) { const a = i * 0.9, r = 0.1 + rnd() * 0.12; b.ball(i % 2 ? C.leaf : C.leafDark, sin(a) * r, 0.55 + rnd() * 0.45, cos(a) * r, 0.19, 0.26); }
  },
  workbench(b) {
    b.box(C.teak, 0, 0.8, 0, 2.6, 0.08, 0.8); for (const x of [-1.2, 1.2]) b.box(C.steelDark, x, 0, 0, 0.08, 0.8, 0.7);
    b.box(C.red, -0.8, 0.88, 0.1, 0.5, 0.24, 0.26); b.box(C.steel, 0.1, 0.88, 0, 0.45, 0.04, 0.08, 0.5); b.cyl(C.steelDark, 0.8, 0.88, 0, 0.13, 0.18, 0.6, 6);
    b.box(C.hazard, 0, 0.3, 0, 2.3, 0.05, 0.6);
  },
  hull(b, glow) {                                             // a launch on her cradle, plating half done
    for (const z of [-1.1, 0, 1.1]) { b.box(C.teakDark, 0, 0, z, 1.7, 0.16, 0.2); for (const x of [-0.65, 0.65]) b.box(C.teakDark, x, 0.16, z, 0.14, 0.42, 0.16, 0, 0, x * 0.5); }
    b.box(C.red, 0, 0.3, -0.15, 0.7, 0.34, 2.9); b.box(C.steel, 0, 0.62, -0.2, 1.35, 0.46, 2.9);
    b.box(C.steel, 0, 0.62, 1.42, 0.96, 0.46, 0.96, PI / 4); b.box(C.red, 0, 0.3, 1.32, 0.5, 0.34, 0.5, PI / 4);
    b.box(C.teak, 0, 1.08, -0.2, 1.2, 0.03, 2.75); b.box(C.white, 0, 1.1, -0.5, 0.75, 0.55, 0.9); b.box(C.navy, 0, 1.65, -0.5, 0.85, 0.06, 1);
    b.cyl(C.steelDark, 0, 1.7, -0.75, 0.13, 0.36, 0.9, 8); b.box(C.hazard, 0.685, 0.7, 0.4, 0.02, 0.3, 0.7); glow.box('#ffb56b', 0.69, 0.96, 0.75, 0.03, 0.05, 0.05);
  },
  drum(b) { b.cyl(C.navy, 0, 0, 0, 0.27, 0.8, 1, 12); b.cyl(C.brass, 0, 0.36, 0, 0.28, 0.07, 1, 12); },
  crate(b) { b.box(C.teak, 0, 0, 0, 0.85, 0.7, 0.85); for (const x of [-0.36, 0.36]) b.box(C.teakDark, x, 0, 0, 0.1, 0.74, 0.88); b.box(C.teak, 0.05, 0.72, 0.05, 0.5, 0.42, 0.5, 0.4); },
  cabinet(b) { b.box(C.steel, 0, 0, 0, 1.2, 1.05, 0.5); for (const x of [-0.3, 0.3]) for (const y of [0.1, 0.42, 0.74]) { b.box(C.white, x, y, 0.255, 0.52, 0.26, 0.02); b.box(C.brass, x, y + 0.12, 0.27, 0.12, 0.03, 0.02); } },
  bell(b) { b.box(C.teakDark, 0, 0, 0, 0.45, 0.08, 0.45); for (const x of [-0.18, 0.18]) b.box(C.teakDark, x, 0.08, 0, 0.05, 1.2, 0.05); b.box(C.teakDark, 0, 1.26, 0, 0.45, 0.06, 0.08); b.cyl(C.brass, 0, 0.86, 0, 0.15, 0.3, 0.45, 10); },
  globe(b) { b.cyl(C.teakDark, 0, 0, 0, 0.22, 0.06, 1, 8); b.cyl(C.teak, 0, 0.06, 0, 0.04, 0.6, 1, 6); b.ball(C.sea, 0, 0.98, 0, 0.32); b.ring(C.brass, 0, 0.98, 0, 0.36, 0.02, 0, 0.5); b.box(C.green, 0.12, 0.98, 0.22, 0.22, 0.2, 0.12, 0.5); },
  flag(b) { b.cyl(C.brass, 0, 0, 0, 0.16, 0.05); b.cyl(C.teakDark, 0, 0.05, 0, 0.025, 2.3, 1, 6); b.ball(C.brass, 0, 2.38, 0, 0.05); b.box(C.white, 0.05, 1.05, 0.03, 0.34, 1.2, 0.05, 0.4); b.box(C.navy, 0.05, 1.45, 0.035, 0.345, 0.35, 0.055, 0.4); },
};
function seatBlock(b, w) {
  b.box(C.leather, 0, 0.08, 0, w, 0.22, 0.85); b.box(C.leather, 0, 0.3, -0.36, w, 0.5, 0.18);
  for (const x of [-1, 1]) b.box(shade(C.leather, 0.85), x * (w / 2 - 0.08), 0.08, 0, 0.16, 0.5, 0.85);
  const places = Math.round((w - 0.3) / 0.9) || 1, each = (w - 0.34) / places;
  for (let i = 0; i < places; i++) b.box(shade(C.leather, 1.25), (i - (places - 1) / 2) * each, 0.3, 0.06, each - 0.04, 0.12, 0.7);
}

// ---------- outside ----------
function surroundings(b, glow, { bounds, inside }) {
  for (const r of inside) {
    b.box(C.concreteDark, r.x, -1.6, r.z, r.x1 - r.x0 + 4.4, 1.5, r.z1 - r.z0 + 4.4);
    b.box(C.concrete, r.x, -0.1, r.z, r.x1 - r.x0 + 4.6, 0.085, r.z1 - r.z0 + 4.6);
  }
  const main = inside[0], south = main.z1 + 1.8, east = main.x1 + 1.8;
  for (let x = main.x0; x <= main.x1; x += 4.25) { b.cyl(C.steelDark, x, -0.02, south, 0.14, 0.28, 1, 8); b.cyl(C.steelDark, x, 0.26, south, 0.2, 0.08, 1, 8); }
  // Front steps and pontoon, with two lamps
  b.box(C.teak, 0.75, -0.5, 16.2, 3, 0.12, 4.6); for (const x of [-0.6, 2.1]) for (const z of [15, 18.2]) b.cyl(C.teakDark, x, -1.6, z, 0.12, 1.9, 1, 7);
  b.box(C.carpet, 0.75, -0.012, 13.1, 2.2, 0.01, 2.1);
  for (const x of [-1.1, 2.6]) { b.cyl(C.navyDark, x, 0, 12.9, 0.05, 2.1, 1, 6); glow.ball(C.lamp, x, 2.2, 12.9, 0.16); }
  // Slipway rails into the water
  for (const z of [0.75, 1.85]) b.box(C.steelDark, east + 0.7, -0.45, z, 7, 0.1, 0.12, 0, 0, -0.16);
  // A harbour launch alongside (our own design)
  b.at(-7, 16.4, PI / 2, -0.75);
  b.box(C.navy, 0, -0.1, -0.3, 1.7, 0.75, 4); b.box(C.navy, 0, -0.1, 1.72, 1.2, 0.75, 1.2, PI / 4); b.box(C.teak, 0, 0.65, -0.3, 1.5, 0.03, 3.8);
  b.box(C.white, 0, 0.66, -0.4, 1.05, 0.85, 1.5); b.box(C.navyDark, 0, 1.5, -0.4, 1.2, 0.07, 1.7); b.cyl(C.brass, 0, 1.55, -0.8, 0.16, 0.5, 0.9, 8);
  glow.box(C.lamp, 0, 1.1, 0.36, 0.7, 0.24, 0.02); b.at();
  // Buoys
  for (const [x, z, c] of [[12, 19, C.red], [-22.5, 9, C.green], [bounds.x1 + 7, 7, C.red]]) {
    b.cyl(c, x, -1.1, z, 0.55, 0.5, 0.9, 10); b.cyl(c, x, -0.6, z, 0.3, 1.1, 0.25, 6); glow.ball(c === C.red ? '#ff7a66' : '#7be0a0', x, 0.6, z, 0.12);
  }
  // Signal mast at the corner of the quay
  const mx = main.x0 - 1.2, mz = main.z1 + 1.2;
  b.cyl(C.white, mx, 0, mz, 0.09, 6.4, 0.6, 8); b.box(C.white, mx, 5, mz, 2.4, 0.07, 0.07, PI / 4);
  [C.red, C.white, C.navy, C.hazard, C.red].forEach((c, i) => b.box(c, mx + 0.55, 4.45 - i * 0.62, mz - 0.55, 0.6, 0.42, 0.03, PI / 4));
}

// ---------- walls ----------
function walls(b, outer, partitions) {
  const t = WALL.thick, size = ([x0, z0, x1, z1]) => [x1 - x0 + t, z1 - z0 + t];
  for (const w of outer) for (const s of solidParts(w)) {
    const [w1, d1] = size(s), x = (s[0] + s[2]) / 2, z = (s[1] + s[3]) / 2;
    b.box(C.navy, x, 0, z, w1, WALL.low - 0.05, d1); b.box(C.brass, x, WALL.low - 0.05, z, w1 + 0.03, 0.05, d1 + 0.03);
  }
  for (const s of partitions.map(p => [p.x0, p.z0, p.x1, p.z1])) {
    const [w1, d1] = size(s).map(k => k === t ? 0.12 : k), x = (s[0] + s[2]) / 2, z = (s[1] + s[3]) / 2;
    b.box(C.navy, x, 0, z, w1, 0.34, d1); b.box(C.white, x, 0.34, z, w1 - 0.02, WALL.partition - 0.4, d1 - 0.02);
    b.box(C.teak, x, WALL.partition - 0.06, z, w1 + 0.06, 0.06, d1 + 0.06);
  }
}
/** The upper part of the outer walls on one side, with what hangs on it. */
function upperWall(outer, b, glow) {
  const y = WALL.low, t = WALL.thick;
  for (const w of outer) for (const [x0, z0, x1, z1] of solidParts(w)) {
    const alongX = z0 === z1, len = (alongX ? x1 - x0 : z1 - z0) + t;
    // Local frame: X along the wall, +Z towards the rooms
    b.at((x0 + x1) / 2, (z0 + z1) / 2, Math.atan2(-w.nx, -w.nz)); glow.at((x0 + x1) / 2, (z0 + z1) / 2, Math.atan2(-w.nx, -w.nz));
    b.box(C.navy, 0, y, 0, len, 0.75, t - 0.01); b.box(C.brass, 0, y + 0.75, 0, len, 0.04, t + 0.03);
    b.box(C.white, 0, y + 0.79, 0, len, WALL.tall - y - 0.87, t - 0.01); b.box(C.teak, 0, WALL.tall - 0.08, 0, len + 0.04, 0.08, t + 0.06);
    const n = max(1, Math.round(len / 3.2));
    for (let i = 0; i < n; i++) {
      const x = ((i + 0.5) / n - 0.5) * len;
      glow.disc(C.glass, x, 2.05, t / 2 + 0.004, 0.36, 0); b.ring(C.brass, x, 2.05, t / 2, 0.38, 0.05);
      if (i < n - 1) {
        const m = x + len / n / 2, kind = (i + (alongX ? 0 : 1)) % 3;
        if (kind === 0) { b.ring(C.white, m, 2, t / 2 + 0.05, 0.25, 0.075); for (const a of [0.8, 2.37, 3.94, 5.51]) b.box(C.red, m + cos(a) * 0.25, 1.92 + sin(a) * 0.25, t / 2 + 0.05, 0.14, 0.16, 0.17, 0, 0, a); }
        else if (kind === 1) { b.box(C.teakDark, m, 1.65, t / 2 + 0.02, 0.95, 0.68, 0.04); b.box(C.sea, m, 1.71, t / 2 + 0.03, 0.83, 0.56, 0.04); b.box(C.green, m + 0.12, 1.8, t / 2 + 0.035, 0.3, 0.2, 0.04, 0, 0, 0.4); }
        else [C.red, C.white, C.navy, C.hazard].forEach((c, k) => b.box(c, m - 0.42 + k * 0.28, 2.18 - Math.abs(k - 1.5) * -0.05, t / 2 + 0.03, 0.22, 0.28, 0.02));
      }
    }
  }
  b.at(); glow.at();
}

// ---------- order board ----------
function wrap(ctx, text, width, lines) {
  const out = [];
  let line = '';
  for (const word of text.replace(/\s+/g, ' ').trim().split(' ')) {
    const next = line ? `${line} ${word}` : word;
    if (!line || ctx.measureText(next).width <= width) line = next;
    else { out.push(line); line = word; }
  }
  if (line) out.push(line);
  const cut = out.length > lines;
  return out.slice(0, lines).map((l, i) => {
    let more = cut && i === lines - 1;
    while (l && ctx.measureText(l + (more ? '…' : '')).width > width) { l = l.slice(0, -1); more = true; }
    return l + (more ? '…' : '');
  });
}
function createBoard(place) {
  const canvas = document.createElement('canvas');
  canvas.width = 1536; canvas.height = 616;
  const ctx = canvas.getContext('2d'), texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace; texture.anisotropy = 4;
  const geometry = new THREE.PlaneGeometry(5.6, 2.24), material = new THREE.MeshBasicMaterial({ map: texture });
  const group = new THREE.Group();
  for (const back of [0, 1]) {                                // readable from both sides, whichever wall is lowered
    const m = new THREE.Mesh(geometry, material);
    m.position.set(place.x, 1.83, place.z + (back ? -0.05 : 0.05)); m.rotation.y = back * PI;
    group.add(m);
  }
  function draw(tasks, colorOf) {
    const { width: W, height: H } = canvas, open = tasks.filter(t => t.status !== 'done'), done = tasks.length - open.length;
    ctx.fillStyle = '#20405f'; ctx.fillRect(0, 0, W, H);
    ctx.fillStyle = '#f3ecd7'; ctx.font = '600 46px system-ui, sans-serif'; ctx.textBaseline = 'alphabetic';
    ctx.fillText('ORDERS', 28, 58);
    ctx.font = '32px system-ui, sans-serif'; ctx.textAlign = 'right';
    ctx.fillText(tasks.length ? `${open.length} open · ${done} done` : 'none posted', W - 28, 56); ctx.textAlign = 'left';
    const [cols, rows] = open.length > 6 ? [4, 3] : [3, 2], gap = 16, big = rows === 2 ? 1.35 : 1, w = (W - 56 - gap * (cols - 1)) / cols, h = (H - 92 - gap * rows) / rows;
    const room = cols * rows, list = open.length > room ? open.slice(0, room - 1) : open;
    list.forEach((t, i) => {
      const x = 28 + (i % cols) * (w + gap), y = 84 + Math.floor(i / cols) * (h + gap), under = t.status !== 'open';
      ctx.fillStyle = '#f3ecd7'; ctx.fillRect(x, y, w, h);
      ctx.fillStyle = colorOf(t.assignee); ctx.fillRect(x, y, 14, h);
      ctx.fillStyle = '#20354d'; ctx.font = `600 ${28 * big}px system-ui, sans-serif`;
      wrap(ctx, `#${t.id} ${t.assignee || 'unassigned'}${under ? ` · ${t.status}` : ''}`, w - 40, 1).forEach(l => ctx.fillText(l, x + 28, y + 36 * big));
      ctx.font = `${26 * big}px system-ui, sans-serif`;
      wrap(ctx, String(t.summary || t.title || ''), w - 40, rows === 2 ? 4 : 3).forEach((l, k) => ctx.fillText(l, x + 28, y + (72 + k * 31) * big));
    });
    if (list.length < open.length) {
      ctx.fillStyle = '#f3ecd7'; ctx.font = '32px system-ui, sans-serif';
      ctx.fillText(`+ ${open.length - list.length} more`, 28 + (cols - 1) * (w + gap) + 20, 84 + (rows - 1) * (h + gap) + h / 2 + 10);
    }
    texture.needsUpdate = true;
  }
  draw([], () => C.steel);
  return { group, draw, setLight: k => material.color.setScalar(1 - k * 0.25), dispose() { texture.dispose(); geometry.dispose(); material.dispose(); } };
}

// ---------- water ----------
function createWater() {
  const geometry = new THREE.PlaneGeometry(190, 190, 72, 72).rotateX(-PI / 2);
  const material = new THREE.MeshLambertMaterial({ flatShading: true }), time = { value: 0 };
  material.onBeforeCompile = s => {
    s.uniforms.uTime = time;
    s.vertexShader = 'uniform float uTime;\n' + s.vertexShader.replace('#include <begin_vertex>', `#include <begin_vertex>
      transformed.y += sin(position.x * .55 + uTime) * .11 + sin(position.z * .73 + uTime * 1.3) * .09 + sin((position.x + position.z) * .31 - uTime * .7) * .1;`);
  };
  const mesh = new THREE.Mesh(geometry, material);
  mesh.position.y = -1.05;
  return { mesh, time, material };
}

const DAY = { sky: '#a9d3e2', water: '#62aec6', sun: '#fff1d6', sunI: 2.5, up: '#f4fbff', down: '#a08d78', hemiI: 1.75, glow: 0.92 };
const NIGHT = { sky: '#14263d', water: '#1c4060', sun: '#9dbcf0', sunI: 0.95, up: '#8fa8d2', down: '#8a6d58', hemiI: 1.6, glow: 1.25 };

/** Builds the whole place. `night` runs from 0 (day) to 1. */
export function createRooms(layout) {
  seed = 7;
  const group = new THREE.Group(), trash = [];
  const keep = x => { trash.push(x); return x; };
  const solidMat = keep(new THREE.MeshLambertMaterial({ vertexColors: true }));
  const glowMat = keep(new THREE.MeshBasicMaterial({ vertexColors: true }));
  const mesh = (geometry, material, parent = group) => { const m = new THREE.Mesh(keep(geometry), material); m.matrixAutoUpdate = false; m.updateMatrix(); parent.add(m); return m; };

  const b = new Batch(), glow = new Batch(), r = layout.rooms;
  planks(b, r.command, C.teakDark); tiles(b, r.desk, C.lino); planks(b, r.meeting, C.teak); tiles(b, layout.corridor, C.cream, 1);
  tiles(b, r.review, '#a9bccb', 1); planks(b, r.front, C.teak); tiles(b, r.archive, '#8fa393', 0.95); tiles(b, r.dock, C.plate, 1.25, 0.12); planks(b, r.lounge, '#a87b52');
  rug(b, -11, -7.4, 6.6, 4.4, C.carpet, C.brass); rug(b, 0.75, 8.5, 6, 3.6, C.carpet, C.brass); anchor(b, 0.75, 8.6, 1.05, C.brass);
  rug(b, 8, 8, 4.4, 4.2, '#8f4b41', C.cream); rug(b, 14.6, 8, 3.6, 3.4, '#48715f', C.cream);
  for (let x = r.dock.x0 + 0.3; x < r.dock.x1 - 0.3; x += 0.6) b.flat(x % 1.2 < 0.6 ? C.hazard : C.steelDark, x, -2, min(x + 0.6, r.dock.x1), -1.85, 0.012);
  for (const z of [0.75, 1.85]) b.box(C.steelDark, 14.6, 0, z, 6.4, 0.05, 0.12);
  walls(b, layout.outer, layout.partitions);
  for (const f of layout.furniture) { b.at(f.x, f.z, f.turn * PI / 2); glow.at(f.x, f.z, f.turn * PI / 2); FURNITURE[f.type](b, glow); }
  for (const t of layout.tables) for (const s of t.seats) { b.at(s.sit.x, s.sit.z, s.sit.yaw); chair(b, C.leather); }
  b.at(); glow.at();
  surroundings(b, glow, layout);
  const solid = mesh(b.geometry(), solidMat);
  solid.castShadow = solid.receiveShadow = true;
  mesh(glow.geometry(), glowMat);

  // One mesh per side: the scene hides the sides that stand between the camera and the rooms.
  const sides = [];
  for (const [nx, nz] of [[0, -1], [0, 1], [-1, 0], [1, 0]]) {
    const upper = new Batch(), lit = new Batch(), side = new THREE.Group();
    upperWall(layout.outer.filter(w => w.nx === nx && w.nz === nz), upper, lit);
    mesh(upper.geometry(), solidMat, side).receiveShadow = true; mesh(lit.geometry(), glowMat, side);
    group.add(side); sides.push({ nx, nz, side });
  }

  // Pools of lamplight on the floor, at night: one additive mesh.
  const pools = [], P = new THREE.RingGeometry(0, 1, 28, 6).toNonIndexed();
  const pool = (x, z, radius, k = 1) => pools.push([x, z, radius, k]);
  for (const s of layout.seats.desk) pool(s.sit.x + 0.3, s.sit.z + 0.7, 1.7, 0.55);
  for (const t of layout.tables) pool(t.x, t.z, 2.3, 0.6);
  for (const s of layout.seats.review) pool(s.sit.x, 0.6, 1.5, 0.6);
  for (const [x, z, k] of [[-11, -7.4, 4], [0.75, 8, 4.4], [8, 8, 3.4], [14.6, 8.4, 3.4], [13.8, 1.2, 3], [8, 1.2, 2.6], [-1.1, 13, 1.8], [2.6, 13, 1.8], [-14, -3, 2.4], [-6, -3, 2.4], [3, -3, 2.4], [10, -3, 2.4]]) pool(x, z, k, 0.7);
  const pp = [], pc = [], warm = new THREE.Color('#ffb45c');
  for (const [x, z, radius, k] of pools) for (let i = 0; i < P.attributes.position.count; i++) {
    const lx = P.attributes.position.getX(i), ly = P.attributes.position.getY(i), f = k * max(0, 1 - lx * lx - ly * ly) ** 2;
    pp.push(x + lx * radius, 0.035, z - ly * radius); pc.push(warm.r * f, warm.g * f, warm.b * f);
  }
  P.dispose();
  const poolGeo = new THREE.BufferGeometry();
  poolGeo.setAttribute('position', new THREE.Float32BufferAttribute(pp, 3)); poolGeo.setAttribute('color', new THREE.Float32BufferAttribute(pc, 3));
  const poolMat = keep(new THREE.MeshBasicMaterial({ vertexColors: true, transparent: true, blending: THREE.AdditiveBlending, depthWrite: false }));
  const poolMesh = mesh(poolGeo, poolMat);

  // Desks: her colour on the front panel, lamp and screen lit while she works there.
  const count = layout.seats.desk.length, box = keep(new THREE.BoxGeometry(1, 1, 1)), dummy = new THREE.Object3D();
  const panels = new THREE.InstancedMesh(box, keep(new THREE.MeshLambertMaterial()), count), lamps = new THREE.InstancedMesh(box, keep(new THREE.MeshBasicMaterial()), count * 2);
  const put = (m, i, x, y, z, w, h, d, ry = 0) => { dummy.position.set(x, y, z); dummy.rotation.set(0, ry, 0); dummy.scale.set(w, h, d); dummy.updateMatrix(); m.setMatrixAt(i, dummy.matrix); };
  layout.furniture.filter(f => f.type === 'desk').forEach((f, i) => {
    put(panels, i, f.x, 0.38, f.z + 0.35, 1.5, 0.6, 0.04);
    put(lamps, i * 2, f.x + 0.62, 1.1, f.z + 0.16, 0.2, 0.09, 0.2, 0.4); put(lamps, i * 2 + 1, f.x - 0.425, 1.03, f.z + 0.118, 0.5, 0.28, 0.01, 0.25);
  });
  panels.receiveShadow = true;
  const vacant = new THREE.Color('#7d8b98'), off = new THREE.Color('#5b5a50'), dark = new THREE.Color('#22333f'), on = new THREE.Color(C.lamp).multiplyScalar(1.5), screen = new THREE.Color(C.screen);
  const setDesk = (i, { color, lit }) => {
    if (!(i < count)) return;
    if (color !== undefined) { try { tint.copy(vacant); if (color) tint.set(color); } catch { /* keeps the vacant grey */ } panels.setColorAt(i, tint); panels.instanceColor.needsUpdate = true; }
    if (lit !== undefined) { lamps.setColorAt(i * 2, lit ? on : off); lamps.setColorAt(i * 2 + 1, lit ? screen : dark); lamps.instanceColor.needsUpdate = true; }
  };
  for (let i = 0; i < count; i++) setDesk(i, { color: null, lit: false });
  group.add(panels, lamps);

  // What makes a table an operation's: her flagship's colour on the cloth, a chart, a standard bearing the colour.
  let cloth = null;
  function setTables(taken) {                                 // [{slot, color}]
    if (cloth) { cloth.geometry.dispose(); group.remove(cloth); cloth = null; }
    if (!taken.length) return;
    const t = new Batch();
    for (const { slot, color } of taken) {
      const { x, z } = layout.tables[slot];
      t.at(x, z);
      t.cyl(color, 0, 0.75, 0, 0.7, 0.012, 1, 20); t.cyl(C.paper, 0, 0.762, 0, 0.6, 0.006, 1, 20); t.box(C.sea, 0.1, 0.768, 0.14, 0.6, 0.006, 0.42, 0.3); t.box(C.green, 0.2, 0.774, 0.18, 0.2, 0.006, 0.16, 0.8);
      t.cyl(C.brass, 0, 0.75, -0.2, 0.09, 0.04, 1, 10); t.cyl(C.brass, 0, 0.79, -0.2, 0.018, 0.95, 1, 6); t.box(color, 0.21, 1.4, -0.2, 0.4, 0.3, 0.02); t.ball(C.brass, 0, 1.77, -0.2, 0.035);
    }
    cloth = new THREE.Mesh(t.geometry(), solidMat);
    cloth.receiveShadow = true;
    group.add(cloth);
  }

  const board = keep(createBoard(layout.furniture.find(f => f.type === 'board')));
  group.add(board.group);
  const water = createWater();
  keep(water.material); keep(water.mesh.geometry); group.add(water.mesh);

  const hemi = new THREE.HemisphereLight(), sun = new THREE.DirectionalLight();
  const { bounds } = layout, reach = max(bounds.x1 - bounds.x0, bounds.z1 - bounds.z0) / 2 + 4;
  sun.position.set(bounds.x + 15, 30, bounds.z + 5); sun.target.position.set(bounds.x, 0, bounds.z);
  sun.castShadow = true; sun.shadow.mapSize.set(2048, 2048); sun.shadow.bias = -0.0006; sun.shadow.normalBias = 0.03;
  Object.assign(sun.shadow.camera, { left: -reach, right: reach, top: reach, bottom: -reach, near: 1, far: 70 });
  group.add(hemi, sun, sun.target);

  const sky = new THREE.Color(), mix = (a, z, k, out) => out.set(a).lerp(tint.set(z), k), num = (a, z, k) => a + (z - a) * k;
  function setNight(k) {
    mix(DAY.sky, NIGHT.sky, k, sky); mix(DAY.water, NIGHT.water, k, water.material.color); mix(DAY.sun, NIGHT.sun, k, sun.color);
    mix(DAY.up, NIGHT.up, k, hemi.color); mix(DAY.down, NIGHT.down, k, hemi.groundColor);
    sun.intensity = num(DAY.sunI, NIGHT.sunI, k); hemi.intensity = num(DAY.hemiI, NIGHT.hemiI, k); glowMat.color.setScalar(num(DAY.glow, NIGHT.glow, k));
    poolMat.color.setScalar(k * 0.48); poolMesh.visible = k > 0.01; board.setLight(k);
  }
  setNight(0);

  return {
    group, sky, sun, setNight, setDesk, setTables, drawBoard: board.draw, boardMeshes: board.group.children,
    setTime: t => { water.time.value = t; },
    /** (dx, dz): from the target towards the camera. */
    cutAway: (dx, dz) => { for (const s of sides) s.side.visible = s.nx * dx + s.nz * dz < 0.05; },
    dispose() { setTables([]); panels.dispose(); lamps.dispose(); sun.shadow.map?.dispose(); for (const x of trash) x.dispose(); group.removeFromParent(); },
  };
}
