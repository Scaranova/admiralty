// The fleet's characters: original low-poly adults, built in code, each drawn from her ship's history.
// One SkinnedMesh per character (one draw call): every vertex is bound to one bone, colours are per vertex,
// all characters share one material. Props and effects are bones too, scaled to zero when not in use.
import * as THREE from 'three';
import { clone as cloneSkinned } from 'three/addons/utils/SkeletonUtils.js';
import { loadCustom } from './models.js';

export const ACTIVITIES = ['idle', 'think', 'work', 'review', 'attention', 'wait', 'damaged', 'talk'];

// ---------- skeleton ----------
// name, parent, position in model space (bind pose). Facing +Z, so +X is her port (left) side.
const BONES = [
  ['root', null, [0, 0, 0]],
  ['hips', 'root', [0, 0.9, 0]],
  ['torso', 'hips', [0, 0.98, 0]],
  ['head', 'torso', [0, 1.45, 0]],
  ['armL', 'torso', [0.23, 1.36, 0]],
  ['foreL', 'armL', [0.25, 1.1, 0]],
  ['armR', 'torso', [-0.23, 1.36, 0]],
  ['foreR', 'armR', [-0.25, 1.1, 0]],
  ['legL', 'hips', [0.1, 0.9, 0]],
  ['shinL', 'legL', [0.1, 0.48, 0]],
  ['legR', 'hips', [-0.1, 0.9, 0]],
  ['shinR', 'legR', [-0.1, 0.48, 0]],
  // props, in the hands
  ['pad', 'foreL', [0.25, 0.82, 0.05]],
  ['pen', 'foreR', [-0.25, 0.82, 0.05]],
  // effects, above the head
  ['dot1', 'root', [0.2, 1.95, 0]],
  ['dot2', 'root', [0.3, 2.08, 0]],
  ['dot3', 'root', [0.42, 2.22, 0]],
  ['smoke1', 'root', [-0.12, 1.9, 0]],
  ['smoke2', 'root', [0.1, 2.05, 0]],
  ['smoke3', 'root', [-0.05, 2.22, 0]],
];
const INDEX = Object.fromEntries(BONES.map((b, i) => [b[0], i]));
const PROPS = ['pad', 'pen', 'dot1', 'dot2', 'dot3', 'smoke1', 'smoke2', 'smoke3'];

// ---------- geometry builder ----------
const unit = {};
const prim = (key, make) => (unit[key] ||= (g => (g.index ? g.toNonIndexed() : g))(make()));
const BOX = () => prim('box', () => new THREE.BoxGeometry(1, 1, 1));
const CYL = (n = 8) => prim('cyl' + n, () => new THREE.CylinderGeometry(0.5, 0.5, 1, n));
const TAPER = (t, n = 8) => prim(`tap${t}_${n}`, () => new THREE.CylinderGeometry(0.5 * t, 0.5, 1, n));
const BALL = () => prim('ball', () => new THREE.IcosahedronGeometry(0.5, 1));
const DOME = () => prim('dome', () => new THREE.SphereGeometry(0.5, 10, 4, 0, Math.PI * 2, 0, Math.PI / 2));
const RING = () => prim('ring', () => new THREE.TorusGeometry(0.4, 0.1, 6, 12));

const m4 = new THREE.Matrix4(), quat = new THREE.Quaternion(), eul = new THREE.Euler();
const v3 = new THREE.Vector3(), scl = new THREE.Vector3(), col = new THREE.Color();

class Builder {
  constructor() { this.pos = []; this.col = []; this.idx = []; }
  add(bone, geo, color, [x, y, z], [sx, sy, sz], [rx, ry, rz] = [0, 0, 0]) {
    m4.compose(v3.set(x, y, z), quat.setFromEuler(eul.set(rx, ry, rz, 'YXZ')), scl.set(sx, sy, sz));
    const p = geo.attributes.position;
    col.set(color);
    for (let i = 0; i < p.count; i++) {
      v3.fromBufferAttribute(p, i).applyMatrix4(m4);
      this.pos.push(v3.x, v3.y, v3.z);
      this.col.push(col.r, col.g, col.b);
      this.idx.push(INDEX[bone]);
    }
  }
  box(b, c, p, s, r) { this.add(b, BOX(), c, p, s, r); }
  cyl(b, c, p, s, r, n) { this.add(b, CYL(n), c, p, s, r); }
  ball(b, c, p, s, r) { this.add(b, BALL(), c, p, s, r); }
  build() {
    const g = new THREE.BufferGeometry();
    const n = this.idx.length;
    const skinIndex = new Uint16Array(n * 4), skinWeight = new Float32Array(n * 4);
    for (let i = 0; i < n; i++) { skinIndex[i * 4] = this.idx[i]; skinWeight[i * 4] = 1; }
    g.setAttribute('position', new THREE.Float32BufferAttribute(this.pos, 3));
    g.setAttribute('color', new THREE.Float32BufferAttribute(this.col, 3));
    g.setAttribute('skinIndex', new THREE.Uint16BufferAttribute(skinIndex, 4));
    g.setAttribute('skinWeight', new THREE.Float32BufferAttribute(skinWeight, 4));
    g.computeVertexNormals(); // non-indexed: flat facets
    return g;
  }
}

// ---------- naval parts ----------
const GUN = '#3d444c', STEEL = '#8b949e', DECK = '#b08a5a', DARK = '#22262c', GOLD = '#d9b13b', WHITE = '#eef1f4';

/** A turret with `n` barrels, facing +Z, base centre at (x,y,z). */
function turret(b, bone, x, y, z, n, k = 1, color = STEEL, yaw = 0, pitch = -0.12) {
  const w = (0.08 + 0.04 * n) * k;
  const c = Math.cos(yaw), s = Math.sin(yaw);
  b.cyl(bone, DARK, [x, y - 0.035 * k, z], [w * 0.8, 0.03 * k, w * 0.8]);
  b.box(bone, color, [x, y + 0.015 * k, z], [w, 0.08 * k, 0.13 * k], [0, yaw, 0]);
  for (let i = 0; i < n; i++) {
    const o = (i - (n - 1) / 2) * 0.042 * k, d = 0.14 * k;
    b.cyl(bone, GUN, [x + c * o + s * d, y + 0.035 * k, z - s * o + c * d], [0.024 * k, 0.19 * k, 0.024 * k],
      [Math.PI / 2 + pitch, yaw, 0], 6);
  }
}
function funnel(b, bone, x, y, z, h, d, rx = 0, rz = 0, color = STEEL) {
  b.cyl(bone, color, [x, y, z], [d, h, d * 1.3], [rx, 0, rz]);
  b.cyl(bone, DARK, [x - Math.sin(rz) * h / 2, y + Math.cos(rz) * Math.cos(rx) * h / 2, z + Math.sin(rx) * h / 2],
    [d * 1.08, 0.04, d * 1.4], [rx, 0, rz]);
}
/** Flight deck carried upright on her back, island on side `side` (+1 port, -1 starboard). */
function flightDeck(b, side, hull, deck, camo) {
  const z = -0.23;
  b.box('torso', hull, [0, 1.3, z], [0.46, 0.86, 0.07]);
  b.box('torso', deck, [0, 1.3, z - 0.042], [0.4, 0.94, 0.025]);
  if (camo) for (let i = 0; i < 5; i++)
    b.box('torso', camo, [i % 2 ? 0.08 : -0.08, 0.93 + i * 0.19, z - 0.058], [0.26, 0.09, 0.012], [0, 0, i % 2 ? 0.55 : -0.55]);
  for (let i = 0; i < 6; i++) b.box('torso', WHITE, [0, 0.9 + i * 0.16, z - 0.066], [0.022, 0.085, 0.008]);
  b.box('torso', hull, [side * 0.29, 1.6, z], [0.09, 0.24, 0.12]);
  b.box('torso', STEEL, [side * 0.29, 1.76, z], [0.07, 0.09, 0.09]);
  b.cyl('torso', DARK, [side * 0.29, 1.87, z], [0.015, 0.16, 0.015], [0, 0, 0], 5);
}

// ---------- body ----------
function body(b, d) {
  const { skin, coat, pants, boots, accent } = d;
  // legs
  for (const [leg, shin, s] of [['legL', 'shinL', 1], ['legR', 'shinR', -1]]) {
    b.add(leg, TAPER(1.25), pants, [s * 0.1, 0.7, 0], [0.13, 0.44, 0.15]);
    b.add(shin, TAPER(1.3), pants, [s * 0.1, 0.3, 0], [0.095, 0.4, 0.11]);
    b.box(shin, boots, [s * 0.1, 0.08, 0.025], [0.13, 0.16, 0.22]);
  }
  // hips and torso
  b.box('hips', pants, [0, 0.9, 0], [0.33, 0.17, 0.2]);
  b.box('hips', DARK, [0, 0.99, 0], [0.34, 0.05, 0.21]);
  b.box('hips', GOLD, [0, 0.99, 0.108], [0.06, 0.04, 0.01]);
  b.add('torso', TAPER(1.3), coat, [0, 1.2, 0], [0.33, 0.42, 0.23]);
  b.box('torso', coat, [0, 1.38, 0], [0.42, 0.09, 0.2]);
  b.box('torso', accent, [0, 1.33, 0.106], [0.06, 0.16, 0.02]); // tie
  b.box('torso', d.collar || WHITE, [0.06, 1.39, 0.1], [0.09, 0.05, 0.04], [0, 0, 0.5]);
  b.box('torso', d.collar || WHITE, [-0.06, 1.39, 0.1], [0.09, 0.05, 0.04], [0, 0, -0.5]);
  b.cyl('torso', skin, [0, 1.44, 0], [0.09, 0.07, 0.09]);
  // arms
  for (const [arm, fore, s] of [['armL', 'foreL', 1], ['armR', 'foreR', -1]]) {
    b.ball(arm, coat, [s * 0.23, 1.36, 0], [0.13, 0.13, 0.13]);
    b.add(arm, TAPER(1.2), coat, [s * 0.245, 1.23, 0], [0.085, 0.27, 0.095]);
    b.add(fore, TAPER(1.25), d.sleeves === 'rolled' ? skin : coat, [s * 0.25, 0.99, 0], [0.065, 0.23, 0.075]);
    b.box(fore, d.sleeves === 'rolled' ? coat : accent, [s * 0.25, d.sleeves === 'rolled' ? 1.095 : 0.9, 0], [0.095, 0.04, 0.1]);
    b.box(fore, d.gloves || skin, [s * 0.25, 0.835, 0], [0.065, 0.09, 0.075]);
  }
  // head and face
  b.ball('head', skin, [0, 1.585, 0], [0.245, 0.27, 0.235]);
  for (const s of [1, -1]) {
    b.box('head', d.eyes || DARK, [s * 0.048, 1.59, 0.113], [0.03, 0.036, 0.012]);
    b.box('head', d.hair, [s * 0.05, 1.63, 0.113], [0.05, 0.012, 0.012]);
  }
  b.box('head', '#b5655c', [0, 1.525, 0.108], [0.05, 0.012, 0.01]);
  hair(b, d);
  hat(b, d);
  if (d.longCoat) {
    for (const s of [1, -1]) b.box('hips', coat, [s * 0.13, 0.75, -0.015], [0.11, 0.4, 0.23], [0, 0, s * 0.09]);
    b.box('hips', coat, [0, 0.73, -0.11], [0.32, 0.44, 0.035], [0.08, 0, 0]);
  }
  // hand props and effects
  b.box('pad', DECK, [0.25, 0.81, 0.09], [0.19, 0.25, 0.022], [-0.5, 0, 0]);
  b.box('pad', WHITE, [0.25, 0.815, 0.104], [0.16, 0.2, 0.01], [-0.5, 0, 0]);
  b.cyl('pen', accent, [-0.25, 0.79, 0.09], [0.025, 0.18, 0.025], [1.2, 0, 0], 6);
  [0.06, 0.085, 0.115].forEach((r, i) => {
    const p = BONES[INDEX['dot' + (i + 1)]][2];
    b.ball('dot' + (i + 1), WHITE, p, [r, r, r]);
    const q = BONES[INDEX['smoke' + (i + 1)]][2];
    b.ball('smoke' + (i + 1), ['#3a3f45', '#565c63', '#777d84'][i], q, [r * 1.8, r * 1.5, r * 1.8]);
  });
}

function hair(b, d) {
  const c = d.hair;
  b.add('head', DOME(), c, [0, 1.615, -0.012], [0.285, 0.27, 0.275], [-0.25, 0, 0]);
  b.box('head', c, [0, 1.565, -0.1], [0.23, 0.14, 0.07]);
  switch (d.hairStyle) {
    case 'long':
      b.box('head', c, [0, 1.38, -0.13], [0.24, 0.42, 0.07], [0.06, 0, 0]);
      for (const s of [1, -1]) b.box('head', c, [s * 0.125, 1.52, 0.03], [0.04, 0.22, 0.07]);
      break;
    case 'ponytail':
      b.ball('head', d.accent, [0, 1.66, -0.15], [0.09, 0.09, 0.09]);
      b.add('head', TAPER(2.6), c, [0, 1.42, -0.24], [0.07, 0.5, 0.08], [0.35, 0, 0]);
      break;
    case 'streamed': // swept back, as if at forty knots
      b.ball('head', d.accent, [0, 1.68, -0.14], [0.08, 0.08, 0.08]);
      b.add('head', TAPER(1.3), c, [0, 1.65, -0.26], [0.11, 0.24, 0.06], [1.35, 0, 0]);
      b.add('head', TAPER(2.4), c, [0, 1.56, -0.45], [0.08, 0.3, 0.045], [0.85, 0, 0]);
      break;
    case 'bun':
      b.ball('head', c, [0, 1.66, -0.14], [0.14, 0.13, 0.13]);
      b.cyl('head', GOLD, [0, 1.67, -0.15], [0.012, 0.24, 0.012], [0, 0, 1.1], 5);
      break;
    case 'bob':
      for (const s of [1, -1]) b.box('head', c, [s * 0.128, 1.54, -0.01], [0.055, 0.17, 0.17]);
      b.box('head', c, [0, 1.525, -0.1], [0.27, 0.13, 0.08]);
      break;
    case 'wavy':
      for (let i = 0; i < 3; i++) for (const s of [1, -1])
        b.ball('head', c, [s * (0.12 + (i % 2) * 0.025), 1.55 - i * 0.1, -0.06], [0.11, 0.13, 0.11]);
      b.ball('head', c, [0, 1.4, -0.11], [0.22, 0.2, 0.12]);
      break;
    case 'spiky':
      for (let i = -2; i <= 2; i++) b.add('head', TAPER(0), c, [i * 0.055, 1.74 - Math.abs(i) * 0.02, -0.03], [0.08, 0.14, 0.09], [-0.4, 0, -i * 0.32]);
      break;
    case 'braids':
      for (const s of [1, -1]) for (let i = 0; i < 4; i++) b.ball('head', i === 3 ? d.accent : c, [s * 0.135, 1.5 - i * 0.08, 0.02], [0.07, 0.095, 0.07]);
      break;
    default: // short
      for (const s of [1, -1]) b.box('head', c, [s * 0.122, 1.6, -0.02], [0.035, 0.09, 0.13]);
  }
}

function hat(b, d) {
  const top = d.hatColor || d.coat;
  switch (d.hat) {
    case 'peaked':
      b.cyl('head', DARK, [0, 1.69, 0], [0.25, 0.045, 0.25]);
      b.add('head', TAPER(1.2, 10), top, [0, 1.735, -0.005], [0.26, 0.06, 0.26]);
      b.box('head', DARK, [0, 1.672, 0.14], [0.17, 0.018, 0.08], [0.2, 0, 0]);
      b.box('head', GOLD, [0, 1.715, 0.136], [0.05, 0.045, 0.012]);
      break;
    case 'beret':
      b.ball('head', d.accent, [0.03, 1.72, -0.01], [0.3, 0.1, 0.29], [0, 0, -0.18]);
      break;
    case 'sailor':
      b.cyl('head', WHITE, [0, 1.71, -0.01], [0.22, 0.07, 0.22], [-0.12, 0, 0]);
      b.cyl('head', d.accent, [0, 1.69, -0.008], [0.225, 0.022, 0.225], [-0.12, 0, 0]);
      break;
    case 'field': // soft field cap
      b.add('head', DOME(), top, [0, 1.66, -0.005], [0.27, 0.19, 0.27]);
      b.box('head', top, [0, 1.665, 0.15], [0.15, 0.018, 0.1], [0.1, 0, 0]);
      break;
    case 'goggles':
      b.cyl('head', DARK, [0, 1.675, 0], [0.275, 0.03, 0.27]);
      for (const s of [1, -1]) {
        b.cyl('head', STEEL, [s * 0.055, 1.685, 0.13], [0.075, 0.035, 0.075], [1.35, 0, 0]);
        b.cyl('head', '#9fe0ef', [s * 0.055, 1.69, 0.15], [0.052, 0.012, 0.052], [1.35, 0, 0]);
      }
      break;
    case 'headset':
      b.add('head', RING(), DARK, [0, 1.6, -0.01], [0.34, 0.36, 0.18]);
      for (const s of [1, -1]) b.ball('head', d.accent, [s * 0.14, 1.585, 0], [0.06, 0.09, 0.09]);
      b.box('head', DARK, [0.1, 1.52, 0.09], [0.012, 0.012, 0.13], [0.2, -0.6, 0]);
      break;
  }
}

// ---------- the fleet: one design per ship ----------
const BASE = { skin: '#e9bd96', hair: '#2b2320', hairStyle: 'short', coat: '#5b6673', pants: '#2f3742', boots: '#1d2025', accent: '#48a', hat: null, height: 1 };

export const DESIGNS = {
  // Flagship: admiral's greatcoat, pagoda mast on her back, four twin 41 cm turrets, bent forward funnel.
  nagato: { coat: '#4d5966', pants: '#333b47', accent: '#c0392b', hair: '#1c1a22', hairStyle: 'long', hat: 'peaked', hatColor: '#e9e6dc', longCoat: true, height: 1.04, gloves: WHITE,
    gear(b) {
      for (let i = 0; i < 6; i++) b.box('torso', i % 2 ? STEEL : '#6d7782', [0, 1.3 + i * 0.13, -0.2 - i * 0.004], [0.22 - i * 0.025 + (i % 2) * 0.07, 0.11, 0.1]);
      funnel(b, 'torso', 0, 1.42, -0.34, 0.24, 0.1, -0.5);
      funnel(b, 'torso', 0, 1.26, -0.4, 0.2, 0.11);
      for (const s of [1, -1]) {
        b.box('torso', '#c0392b', [s * 0.24, 1.43, 0], [0.14, 0.035, 0.17]); // red boards
        turret(b, 'torso', s * 0.34, 1.34, -0.14, 2, 1.15);
        turret(b, 'hips', s * 0.25, 0.95, -0.08, 2, 0.95);
      }
      b.box('torso', GOLD, [0.09, 1.25, 0.116], [0.05, 0.05, 0.012]);
    } },
  // Largest of all: three triple 46 cm turrets, gold chrysanthemum, single raked funnel, clipper-bow collar.
  yamato: { coat: '#6f7781', pants: '#8a6a48', accent: '#8e44ad', hair: '#3a2418', hairStyle: 'ponytail', longCoat: true, height: 1.07, boots: '#4a2a22',
    gear(b) {
      turret(b, 'torso', 0.38, 1.46, -0.16, 3, 1.3);
      turret(b, 'torso', -0.38, 1.46, -0.16, 3, 1.3);
      turret(b, 'hips', 0, 0.98, -0.26, 3, 1.3, STEEL, Math.PI);
      funnel(b, 'torso', 0, 1.45, -0.27, 0.38, 0.14, -0.42);
      b.box('torso', DECK, [0, 1.25, -0.17], [0.34, 0.5, 0.09]);
      b.ball('torso', GOLD, [0, 1.23, 0.135], [0.09, 0.09, 0.03]);
      b.box('head', GOLD, [0.1, 1.68, 0.09], [0.06, 0.06, 0.02], [0, 0, 0.78]);
    } },
  // Sister of Yamato, in workwear: rolled sleeves, hard-worn, one great triple turret on the shoulder, tool belt.
  musashi: { coat: '#4a4f57', pants: '#4b4034', accent: '#6c3483', skin: '#c98e66', hair: '#d8d4cc', hairStyle: 'spiky', sleeves: 'rolled', boots: '#5a3b22', gloves: '#6b5036', height: 1.06,
    gear(b) {
      turret(b, 'torso', 0.34, 1.52, -0.03, 3, 1.55, '#737b84');
      b.box('torso', '#737b84', [0.29, 1.43, -0.03], [0.19, 0.08, 0.24]);
      b.box('torso', DECK, [0, 1.2, -0.16], [0.3, 0.38, 0.09]);
      funnel(b, 'torso', -0.08, 1.45, -0.23, 0.3, 0.12, -0.42);
      for (const [x, c] of [[-0.14, '#7a5230'], [-0.05, '#7a5230'], [0.14, '#7a5230']]) b.box('hips', c, [x, 0.9, 0.12], [0.075, 0.11, 0.05]);
      b.cyl('hips', STEEL, [0.2, 0.82, 0.04], [0.03, 0.26, 0.03]);
      b.box('hips', STEEL, [0.2, 0.68, 0.04], [0.08, 0.05, 0.05]);
    } },
  // Nagato's steady partner: short jacket, bob, field cap, turrets worn low at the hips, straight twin funnels.
  mutsu: { coat: '#6b4440', pants: '#3b3f47', accent: '#a93226', hair: '#7a4326', hairStyle: 'bob', hat: 'field', hatColor: '#a93226', height: 1.0,
    gear(b) {
      for (const s of [1, -1]) {
        turret(b, 'hips', s * 0.29, 1.02, 0, 2, 1.2);
        turret(b, 'hips', s * 0.3, 0.86, -0.1, 2, 1.0);
        funnel(b, 'torso', s * 0.08, 1.4, -0.2, 0.34, 0.1);
      }
      b.box('torso', STEEL, [0, 1.2, -0.16], [0.3, 0.3, 0.08]);
      b.box('torso', GOLD, [-0.09, 1.25, 0.116], [0.05, 0.03, 0.012]);
    } },
  // Takao-class heavy cruiser: the great raked bridge, joined funnels, five twin 20 cm turrets, lookout's binoculars.
  atago: { coat: '#2f4f78', pants: '#26344a', accent: '#2e86c1', hair: '#caa04f', hairStyle: 'wavy', hat: 'beret', height: 1.02,
    gear(b) {
      b.box('torso', '#77828e', [0, 1.36, -0.2], [0.27, 0.44, 0.14], [-0.14, 0, 0]);
      b.box('torso', STEEL, [0, 1.63, -0.23], [0.34, 0.13, 0.17]);
      b.box('torso', '#9fd4ee', [0, 1.65, -0.14], [0.3, 0.03, 0.01]);
      funnel(b, 'torso', 0.1, 1.2, -0.3, 0.36, 0.09, -0.55);
      for (const s of [1, -1]) { turret(b, 'hips', s * 0.24, 0.98, -0.05, 2, 0.8); turret(b, 'hips', s * 0.27, 0.84, -0.13, 2, 0.75); }
      turret(b, 'torso', 0.3, 1.45, -0.06, 2, 0.75);
      for (const s of [1, -1]) b.cyl('torso', DARK, [s * 0.04, 1.19, 0.15], [0.065, 0.1, 0.065], [1.4, 0, 0]);
      b.box('torso', DARK, [0, 1.3, 0.12], [0.16, 0.012, 0.012]);
    } },
  // Agano-class light cruiser: slim, headset, floatplane on a catapult over her shoulder, torpedo tubes, 15 cm twins.
  yahagi: { coat: '#2f6d66', pants: '#23403f', accent: '#1abc9c', hair: '#20303a', hairStyle: 'bun', hat: 'headset', height: 0.99,
    gear(b) {
      b.box('torso', STEEL, [0.14, 1.52, -0.19], [0.07, 0.05, 0.5], [-0.25, 0, 0]);
      b.cyl('torso', '#8ea58c', [0.14, 1.62, -0.19], [0.065, 0.34, 0.065], [Math.PI / 2 - 0.25, 0, 0]);
      b.box('torso', '#8ea58c', [0.14, 1.64, -0.17], [0.42, 0.014, 0.09], [-0.25, 0, 0]);
      b.box('torso', '#c0392b', [0.3, 1.65, -0.17], [0.05, 0.016, 0.05], [-0.25, 0, 0]);
      b.box('torso', '#8ea58c', [0.14, 1.72, -0.39], [0.012, 0.1, 0.06]);
      funnel(b, 'torso', -0.04, 1.28, -0.2, 0.3, 0.1, -0.3);
      for (const s of [1, -1]) turret(b, 'hips', s * 0.24, 0.95, 0, 2, 0.75);
      for (let i = 0; i < 4; i++) b.cyl('hips', GUN, [-0.12 + i * 0.075, 0.9, -0.16], [0.055, 0.34, 0.055], [0, 0, Math.PI / 2 - 1.2], 6);
    } },
  // Kagero-class "lucky" destroyer: sailor work dress and cap, lifebuoy across the back, two funnels, depth charges.
  yukikaze: { coat: '#eef1f4', pants: '#2b4468', accent: '#2f7fc4', collar: '#2b4468', hair: '#5a3a2a', hairStyle: 'bob', hat: 'sailor', height: 0.97,
    gear(b) {
      b.box('torso', '#2b4468', [0, 1.35, -0.115], [0.3, 0.17, 0.02]);
      b.add('torso', RING(), '#e8663d', [0, 1.14, -0.18], [0.46, 0.46, 0.5]);
      for (const s of [1, -1]) b.box('torso', WHITE, [s * 0.18, 1.14, -0.18], [0.085, 0.07, 0.11]);
      funnel(b, 'torso', 0.09, 1.45, -0.19, 0.24, 0.08, -0.2);
      funnel(b, 'torso', -0.09, 1.4, -0.19, 0.2, 0.08, -0.2);
      turret(b, 'hips', -0.24, 0.93, 0.02, 2, 0.75);
      for (let i = 0; i < 3; i++) b.cyl('hips', '#4b5a4b', [-0.11 + i * 0.11, 0.94, -0.15], [0.085, 0.1, 0.085], [0, 0, Math.PI / 2]);
      b.cyl('torso', STEEL, [0.2, 1.62, -0.14], [0.012, 0.5, 0.012], [0, 0, 0], 5);
      b.box('torso', WHITE, [0.29, 1.82, -0.14], [0.17, 0.09, 0.008]);
      b.ball('torso', '#c0392b', [0.29, 1.82, -0.132], [0.05, 0.05, 0.008]);
    } },
  // Forty knots, fifteen torpedo tubes: goggles, windbreaker, streaming tail, three quintuple mounts on her back.
  shimakaze: { coat: '#48c9b0', pants: '#2c3a42', accent: '#f4f6f7', collar: '#2c3a42', hair: '#b9a58a', hairStyle: 'streamed', hat: 'goggles', height: 0.98, boots: '#e8eaed',
    gear(b) {
      for (let row = 0; row < 3; row++) {
        const y = 1.06 + row * 0.16, z = -0.19 - row * 0.015;
        b.box('torso', STEEL, [0, y, z], [0.46, 0.05, 0.13]);
        for (let i = 0; i < 5; i++) {
          b.cyl('torso', GUN, [-0.176 + i * 0.088, y + 0.05, z - 0.03], [0.07, 0.34, 0.07], [Math.PI / 2 + 0.2, 0, 0]);
          b.ball('torso', '#d9534a', [-0.176 + i * 0.088, y + 0.015, z + 0.14], [0.055, 0.055, 0.075]);
        }
      }
      for (const s of [1, -1]) {
        turret(b, 'hips', s * 0.23, 0.92, 0.02, 2, 0.7);
        b.box('torso', WHITE, [s * 0.14, 1.18, 0.105], [0.035, 0.34, 0.02], [0, 0, s * 0.1]);
      }
    } },
  // Akagi: converted hull, long flight deck, the island unusually to PORT, one huge down-curved funnel to starboard.
  akagi: { coat: '#8d4a26', pants: '#3a2f2a', accent: '#d35400', hair: '#191516', hairStyle: 'long', hat: null, height: 1.03, longCoat: true,
    gear(b) {
      flightDeck(b, 1, '#6d747c', DECK);
      b.box('torso', STEEL, [-0.3, 1.34, -0.21], [0.17, 0.13, 0.16]);
      b.cyl('torso', STEEL, [-0.4, 1.23, -0.21], [0.13, 0.26, 0.17], [0, 0, -0.55]);
      b.cyl('torso', DARK, [-0.47, 1.12, -0.21], [0.14, 0.04, 0.18], [0, 0, -0.55]);
      b.box('head', '#d35400', [0, 1.69, 0.05], [0.27, 0.035, 0.2], [0.25, 0, 0]); // hachimaki-style work band
    } },
  // Zuikaku: splinter camouflage deck, island to starboard with two down-turned funnels, braids.
  zuikaku: { coat: '#5d7a4a', pants: '#34442f', accent: '#e67e22', hair: '#4b2f20', hairStyle: 'braids', hat: 'field', hatColor: '#3f5a34', height: 1.0,
    gear(b) {
      flightDeck(b, -1, '#596b5c', '#6f8a52', '#35502f');
      for (const y of [1.3, 1.1]) {
        b.cyl('torso', STEEL, [-0.31, y, -0.22], [0.09, 0.16, 0.11], [0, 0, -0.9]);
        b.cyl('torso', DARK, [-0.375, y - 0.052, -0.22], [0.1, 0.035, 0.12], [0, 0, -0.9]);
      }
      for (const s of [1, -1]) b.box('torso', '#8fa668', [s * 0.11, 1.17, 0.11], [0.09, 0.07, 0.03]);
    } },
  // Shinano: armoured deck on a Yamato hull, funnel integrated in the island and canted outward; calm, pale greatcoat.
  shinano: { coat: '#a9b8d0', pants: '#5c6578', accent: '#4a5a80', hair: '#e8ebf2', hairStyle: 'long', hat: 'peaked', hatColor: '#a9b8d0', longCoat: true, height: 1.05, gloves: '#4a5a80',
    gear(b) {
      flightDeck(b, -1, '#7d8699', '#8e96a5');
      b.box('torso', '#7d8699', [0, 0.89, -0.23], [0.54, 0.1, 0.11]); // anti-torpedo bulge
      b.box('torso', '#7d8699', [0, 1.73, -0.23], [0.5, 0.06, 0.1]);  // armoured lip
      funnel(b, 'torso', -0.37, 1.76, -0.23, 0.24, 0.09, 0, 0.45);
      for (const s of [1, -1]) b.box('torso', GOLD, [s * 0.17, 1.43, 0.05], [0.09, 0.025, 0.1]);
    } },
};

// A ship we do not know: the look of her role, in her colour.
const ROLE_STYLE = {
  flagship: { hat: 'peaked', longCoat: true, turrets: 3, height: 1.04 },
  battleship: { hat: 'field', turrets: 3, height: 1.04 },
  'escort-lead': { hat: 'beret', turrets: 2, height: 1.01 },
  escort: { hat: 'headset', turrets: 2, height: 0.99 },
  destroyer: { hat: 'sailor', turrets: 1, height: 0.97 },
  carrier: { hat: null, deck: true, height: 1.02, longCoat: true },
};
const hash = s => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
const validColor = c => /^#[0-9a-f]{6}$/i.test(c || '');

function designFor(ship) {
  const key = String(ship.name || '').toLowerCase();
  if (Object.hasOwn(DESIGNS, key)) return { ...BASE, ...DESIGNS[key] };
  const style = ROLE_STYLE[ship.role] || ROLE_STYLE.destroyer;
  const h = hash(key);
  const accent = validColor(ship.color) ? ship.color : '#48a9c9';
  return {
    ...BASE, ...style, accent, coat: '#' + new THREE.Color(accent).multiplyScalar(0.55).getHexString(),
    hair: ['#2b2320', '#6a4228', '#caa04f', '#8a3b2a', '#d8d4cc'][h % 5],
    hairStyle: ['short', 'bob', 'ponytail', 'bun', 'long', 'wavy'][(h >>> 3) % 6],
    gear(b) {
      if (style.deck) return flightDeck(b, h & 1 ? 1 : -1, STEEL, DECK);
      for (let i = 0; i < style.turrets; i++) turret(b, i ? 'hips' : 'torso', i === 2 ? -0.28 : 0.3, i ? 0.95 : 1.45, -0.1, 2, 1);
      funnel(b, 'torso', 0, 1.35, -0.2, 0.32, 0.1, -0.3);
    },
  };
}

// ---------- shared resources ----------
let material = null, users = 0;
const geometries = new Map(); // design key -> {geo, refs}

function acquire(key, design) {
  let e = geometries.get(key);
  if (!e) {
    const b = new Builder();
    body(b, design);
    design.gear?.(b);
    geometries.set(key, e = { geo: b.build(), refs: 0 });
  }
  e.refs++;
  material ||= new THREE.MeshLambertMaterial({ vertexColors: true });
  users++;
  return e.geo;
}
function release(key) {
  const e = geometries.get(key);
  if (e && --e.refs === 0) { e.geo.dispose(); geometries.delete(key); }
  if (--users === 0) { material.dispose(); material = null; }
}

// ---------- poses ----------
// A pose writes rotations (radians) on the bones. Negative x swings a limb forward.
const { sin, abs, max } = Math;

function sit(B) {
  B.hips.position.y = 0.52;
  for (const s of ['L', 'R']) { B['leg' + s].rotation.x = -1.52; B['shin' + s].rotation.x = 1.52; }
}

const POSES = {
  idle(B, t) {
    B.torso.rotation.z = sin(t * 0.7) * 0.035;
    B.head.rotation.y = sin(t * 0.43) * 0.5;
    B.armL.rotation.z = 0.08; B.armR.rotation.z = -0.08;
    B.legL.rotation.z = 0.03; B.legR.rotation.z = -0.03;
  },
  think(B, t) { // hand to chin, rising dots
    B.armR.rotation.set(-0.75, 0, 0.3); B.foreR.rotation.set(-1.95, 0, 0.35);
    B.armL.rotation.set(-0.3, 0, -0.15); B.foreL.rotation.set(-0.5, 0, -1.1);
    B.head.rotation.set(-0.12, 0.15, 0.17 + sin(t * 0.9) * 0.05);
    for (let i = 1; i <= 3; i++) B['dot' + i].scale.setScalar(max(0, sin(t * 3 - i * 0.9)) * 0.7 + 0.45);
  },
  work(B, t) { // seated, typing
    sit(B);
    B.torso.rotation.x = 0.12; B.head.rotation.x = 0.1 + sin(t * 1.3) * 0.04;
    for (const [s, k, o] of [['L', 1, 0], ['R', -1, Math.PI]]) {
      B['arm' + s].rotation.set(-0.45, 0, k * 0.05);
      B['fore' + s].rotation.set(-1.1 + max(0, sin(t * 11 + o)) * 0.22, -k * 0.2, 0);
    }
  },
  review(B, t) { // seated, chart held up, pen marking
    sit(B);
    B.torso.rotation.x = 0.05;
    B.head.rotation.set(0.22, 0.12 + sin(t * 1.6) * 0.14, 0);
    B.armL.rotation.set(-0.75, 0, 0); B.foreL.rotation.set(-1.45, -0.35, 0);
    B.armR.rotation.set(-0.6, 0, 0); B.foreR.rotation.set(-1.2 + sin(t * 7) * 0.08, 0.5 + sin(t * 3.5) * 0.15, 0);
    B.pad.scale.setScalar(1.25); B.pen.scale.setScalar(1);
  },
  attention(B, t) { // waving high, hopping on her toes
    B.armR.rotation.set(0, 0, -2.6 + sin(t * 7) * 0.3); B.foreR.rotation.z = -0.35 + sin(t * 7 + 1) * 0.45;
    B.armL.rotation.z = 0.12;
    B.head.rotation.x = -0.12;
    B.hips.position.y += abs(sin(t * 3.5)) * 0.06;
  },
  wait(B, t) { // arms crossed, tapping foot
    B.armL.rotation.set(-0.35, 0, -0.12); B.foreL.rotation.set(-0.95, 0, -1.35);
    B.armR.rotation.set(-0.45, 0, 0.12); B.foreR.rotation.set(-0.85, 0, 1.35);
    B.head.rotation.y = sin(t * 0.6) * 0.25;
    B.legR.rotation.x = -0.14; B.shinR.rotation.x = 0.1 + max(0, sin(t * 6)) * 0.14;
  },
  damaged(B, t) { // slumped, swaying, smoke overhead
    B.hips.position.y = 0.84;
    B.torso.rotation.set(0.42, 0, sin(t * 1.4) * 0.09);
    B.head.rotation.set(0.35, 0, 0.2);
    B.armL.rotation.set(-0.45, 0, 0.1); B.armR.rotation.set(-0.3, 0, -0.1);
    B.legL.rotation.x = B.legR.rotation.x = -0.38; B.shinL.rotation.x = B.shinR.rotation.x = 0.72;
    for (let i = 1; i <= 3; i++) {
      const k = (t * 0.45 + i / 3) % 1;
      const s = B['smoke' + i];
      s.scale.setScalar(sin(k * Math.PI) * 1.2);
      s.position.y = 1.7 + k * 0.65;
    }
  },
  talk(B, t) { // open gestures, nodding
    B.armL.rotation.set(-0.45 + sin(t * 3.1) * 0.25, 0, 0.2); B.foreL.rotation.set(-1.1 + sin(t * 4.3) * 0.4, -0.3, 0);
    B.armR.rotation.set(-0.5 + sin(t * 2.6 + 2) * 0.25, 0, -0.2); B.foreR.rotation.set(-1.15 + sin(t * 3.7 + 1) * 0.4, 0.3, 0);
    B.head.rotation.set(sin(t * 6) * 0.08, sin(t * 1.5) * 0.15, 0);
  },
};

function walkPose(B, t) {
  const w = t * 8;
  for (const [s, o, k] of [['L', 0, 1], ['R', Math.PI, -1]]) {
    B['leg' + s].rotation.x = sin(w + o) * 0.55;
    B['shin' + s].rotation.x = max(0, -Math.cos(w + o)) * 0.9;
    B['arm' + s].rotation.set(-sin(w + o) * 0.45, 0, k * 0.07);
    B['fore' + s].rotation.x = -0.3;
  }
  B.torso.rotation.x = 0.07;
  B.hips.position.y += abs(Math.cos(w)) * 0.04;
}

// ---------- characters ----------
function fromGeometry(ship) {
  const design = designFor(ship);
  const key = JSON.stringify([ship.name, ship.role, ship.color]);
  const geo = acquire(key, design);
  const bones = BONES.map(([name]) => Object.assign(new THREE.Bone(), { name }));
  BONES.forEach(([, parent, p], i) => {
    const up = parent ? BONES[INDEX[parent]][2] : [0, 0, 0];
    bones[i].position.set(p[0] - up[0], p[1] - up[1], p[2] - up[2]);
    if (parent) bones[INDEX[parent]].add(bones[i]);
  });
  const rest = bones.map(b => b.position.clone());
  const mesh = new THREE.SkinnedMesh(geo, material);
  mesh.add(bones[0]);
  bones[0].updateMatrixWorld(true);
  const skeleton = new THREE.Skeleton(bones);
  mesh.bind(skeleton);
  // Generous fixed bounds, for culling and picking in every pose.
  mesh.boundingSphere = new THREE.Sphere(new THREE.Vector3(0, 1, 0), 1.45);
  mesh.boundingBox = new THREE.Box3(new THREE.Vector3(-0.7, 0, -0.7), new THREE.Vector3(0.7, 2.4, 0.7));
  const object3d = new THREE.Group();
  mesh.scale.setScalar(design.height);
  object3d.add(mesh);

  const B = Object.fromEntries(bones.map(b => [b.name, b]));
  let activity = 'idle', walking = false, disposed = false;
  let t = (hash(String(ship.name)) % 100) / 10; // so that they do not move in step

  function pose() {
    bones.forEach((b, i) => { b.position.copy(rest[i]); b.rotation.set(0, 0, 0); b.scale.setScalar(1); });
    for (const n of PROPS) B[n].scale.setScalar(0);
    B.torso.scale.setScalar(1 + sin(t * 1.8) * 0.008); // breathing
    if (walking) walkPose(B, t);
    else POSES[activity](B, t);
  }
  pose();

  return {
    object3d,
    setActivity(name) { activity = Object.hasOwn(POSES, name) ? name : 'idle'; if (!disposed) pose(); },
    setWalking(on) { walking = !!on; if (!disposed) pose(); },
    update(dt) { if (disposed) return; t += dt; pose(); },
    dispose() {
      if (disposed) return;
      disposed = true;
      object3d.removeFromParent();
      skeleton.dispose();
      release(key);
    },
  };
}

// The Admiral's model, scaled to our height, feet on the floor. Clips named like the activities
// (and `walk`) are played when the file has them. Its geometry stays cached for the next use.
function fromCustom(gltf) {
  const model = cloneSkinned(gltf.scene);
  const box = new THREE.Box3().setFromObject(model);
  const h = box.max.y - box.min.y;
  if (!(h > 0) || !Number.isFinite(h)) return null;
  const object3d = new THREE.Group(), fit = new THREE.Group();
  fit.scale.setScalar(1.7 / h);
  model.position.x -= (box.min.x + box.max.x) / 2;
  model.position.y -= box.min.y;
  model.position.z -= (box.min.z + box.max.z) / 2;
  fit.add(model);
  object3d.add(fit);
  const mixer = new THREE.AnimationMixer(model);
  const clips = new Map(gltf.animations.map(c => [c.name.toLowerCase(), c]));
  let activity = 'idle', walking = false, current = null;
  function play() {
    const clip = clips.get(walking ? 'walk' : activity) || clips.get('idle');
    const next = clip ? mixer.clipAction(clip) : null;
    if (next === current) return;
    current?.fadeOut(0.2);
    next?.reset().fadeIn(0.2).play();
    current = next;
  }
  play();
  return {
    object3d,
    setActivity(name) { activity = name; play(); },
    setWalking(on) { walking = !!on; play(); },
    update(dt) { mixer.update(dt); },
    dispose() {
      mixer.stopAllAction();
      mixer.uncacheRoot(model);
      // The clone's skeletons are ours (bone textures on the GPU); its geometry and materials stay cached with the loaded file.
      model.traverse(o => o.skeleton?.dispose());
      object3d.removeFromParent();
    },
  };
}

export async function createCharacter(ship) {
  const gltf = await loadCustom(String(ship.name || '').toLowerCase());
  if (gltf) {
    try {
      const custom = fromCustom(gltf);
      if (custom) return custom;
    } catch (e) {
      console.warn('custom model unusable, using ours:', e);
    }
  }
  return fromGeometry(ship);
}
