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
  ['footL', 'shinL', [0.1, 0.08, 0]],
  ['footR', 'shinR', [-0.1, 0.08, 0]],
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
const HEAD = 1.2, NECK = 1.45;             // heads a little larger than life: faces and hats must read from afar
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
  constructor() { this.pos = []; this.col = []; this.idx = []; this.shine = []; this.finish = null; this.at = new THREE.Matrix4(); }
  add(bone, geo, color, [x, y, z], [sx, sy, sz], [rx, ry, rz] = [0, 0, 0]) {
    m4.compose(v3.set(x, y, z), quat.setFromEuler(eul.set(rx, ry, rz, 'YXZ')), scl.set(sx, sy, sz)).premultiply(this.at);
    const p = geo.attributes.position, grow = bone === 'head' ? HEAD : 1;
    const shine = this.finish ?? FINISH[color] ?? 0;
    // Each part a little darker towards its foot: it sets folds, hems and plating apart without a texture.
    let low = Infinity, high = -Infinity;
    for (let i = 0; i < p.count; i++) { const y = v3.fromBufferAttribute(p, i).applyMatrix4(m4).y; low = Math.min(low, y); high = Math.max(high, y); }
    for (let i = 0; i < p.count; i++) {
      v3.fromBufferAttribute(p, i).applyMatrix4(m4);
      col.set(color).multiplyScalar(0.8 + 0.24 * (v3.y - low) / (high - low || 1));
      this.shine.push(shine);
      this.pos.push(v3.x * grow, (v3.y - NECK) * grow + NECK, v3.z * grow);
      this.col.push(col.r, col.g, col.b);
      this.idx.push(INDEX[bone]);
    }
  }
  /** Draws parts with one finish, whatever their colour: 0 cloth, 1 polished metal. */
  as(finish, draw) { const before = this.finish; this.finish = finish; draw(); this.finish = before; }
  /** Draws a group of parts in its own frame: moved to `p`, turned by `r`. */
  within(p, r, draw) {
    const before = this.at;
    this.at = before.clone().multiply(new THREE.Matrix4().compose(new THREE.Vector3(...p), new THREE.Quaternion().setFromEuler(new THREE.Euler(...r, 'YXZ')), new THREE.Vector3(1, 1, 1)));
    draw();
    this.at = before;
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
    g.setAttribute('shine', new THREE.Float32BufferAttribute(this.shine, 1));
    g.setAttribute('skinIndex', new THREE.Uint16BufferAttribute(skinIndex, 4));
    g.setAttribute('skinWeight', new THREE.Float32BufferAttribute(skinWeight, 4));
    g.computeVertexNormals(); // non-indexed: flat facets
    return g;
  }
}

// ---------- naval parts ----------
// The office is watched from afar: each ship owes her outline to one or two large pieces, not to details.
const GUN = '#4a525b', STEEL = '#98a2ad', HULL = '#7c8792', DECK = '#c99a5f', DARK = '#22262c', GOLD = '#e2b93f', WHITE = '#f4f6f8', RED = '#cf3a2c', GLASS = '#a5dcf2', PLATE = '#b4bdc6';
// How much each naval colour shines; cloth, wood and skin do not.
const FINISH = { [GUN]: 0.9, [STEEL]: 0.6, [HULL]: 0.45, [PLATE]: 0.6, [GOLD]: 1, [GLASS]: 1 };

/** A turret of `n` guns, facing +Z, its foot at `p`: boxed gunhouse, rangefinder ears, white canvas at the gun ports. */
function turret(b, bone, p, n, k = 1, { color = STEEL, yaw = 0, pitch = -0.16 } = {}) {
  const w = (0.07 + 0.042 * n) * k;
  b.within(p, [0, yaw, 0], () => {
    b.cyl(bone, DARK, [0, -0.02 * k, 0], [w * 0.85, 0.05 * k, w * 0.85]);
    b.box(bone, color, [0, 0.045 * k, -0.02 * k], [w, 0.085 * k, 0.17 * k]);
    b.box(bone, PLATE, [0, 0.095 * k, -0.035 * k], [w * 0.8, 0.025 * k, 0.12 * k]);
    b.cyl(bone, color, [0, 0.085 * k, -0.075 * k], [0.035 * k, w * 1.35, 0.035 * k], [0, 0, Math.PI / 2], 6);
    for (let i = 0; i < n; i++) {
      const x = (i - (n - 1) / 2) * 0.047 * k;
      b.box(bone, WHITE, [x, 0.05 * k, 0.075 * k], [0.038 * k, 0.045 * k, 0.05 * k]);
      b.cyl(bone, GUN, [x, 0.052 * k - Math.sin(pitch) * 0.14 * k, 0.2 * k], [0.028 * k, 0.28 * k, 0.028 * k], [Math.PI / 2 + pitch, 0, 0], 5);
    }
  });
}
/** A funnel centred at `p`, black at the top. */
function funnel(b, bone, p, h, d, r = [0, 0, 0], color = HULL, band = null) {
  b.within(p, r, () => {
    b.cyl(bone, color, [0, 0, 0], [d, h, d * 1.35], [0, 0, 0], 10);
    b.cyl(bone, DARK, [0, h / 2 - 0.03, 0], [d * 1.1, 0.09, d * 1.45], [0, 0, 0], 10);
    if (band) b.cyl(bone, band, [0, h * 0.18, 0], [d * 1.06, 0.045, d * 1.4], [0, 0, 0], 10);
  });
}
/** A length of flight deck, upright in its own frame, showing its planking on both faces. */
function deck(b, p, r, w, h, { hull = HULL, face = DECK, dashes = 6, camo = null } = {}) {
  b.within(p, r, () => {
    b.box('torso', hull, [0, 0, 0], [w, h, 0.055]);
    b.box('torso', face, [0, 0, 0], [w * 0.86, h * 1.03, 0.075]);
    for (const z of [0.041, -0.041]) {
      if (camo) for (let i = 0; i < 4; i++) b.box('torso', camo[i % camo.length], [(i % 2 ? 0.16 : -0.16) * w, (i - 1.5) * h * 0.25, z], [w * 0.52, h * 0.13, 0.012], [0, 0, i % 2 ? 0.7 : -0.5]);
      for (let i = 0; i < dashes; i++) b.box('torso', WHITE, [0, (i - (dashes - 1) / 2) * (h / dashes), z * 1.12], [0.035, (h / dashes) * 0.55, 0.012]);
      for (const s of [1, -1]) b.box('torso', RED, [s * w * 0.2, h * 0.47, z * 1.1], [w * 0.28, 0.035, 0.012]);
    }
  });
}
function island(b, p, k = 1, color = STEEL) {
  const [x, y, z] = p;
  b.box('torso', color, [x, y, z], [0.12 * k, 0.26 * k, 0.17 * k]);
  b.box('torso', GLASS, [x, y + 0.075 * k, z], [0.128 * k, 0.035 * k, 0.178 * k]);
  b.box('torso', PLATE, [x, y + 0.17 * k, z], [0.09 * k, 0.1 * k, 0.11 * k]);
  b.cyl('torso', DARK, [x, y + 0.31 * k, z], [0.02, 0.2 * k, 0.02], [0, 0, 0], 5);
  b.box('torso', DARK, [x, y + 0.33 * k, z], [0.13 * k, 0.015, 0.015]);
}

// ---------- body ----------
function body(b, d) {
  const { skin, coat, pants, boots, accent } = d, bare = d.sleeves === 'none', aw = d.arm || 1; // arm: arm thickness
  for (const [leg, shin, s] of [['legL', 'shinL', 1], ['legR', 'shinR', -1]]) {
    if (d.trousers === 'wide') {
      b.add(leg, TAPER(0.85), pants, [s * 0.1, 0.68, 0], [0.185, 0.46, 0.2]);
      b.add(shin, TAPER(0.85), pants, [s * 0.1, 0.32, 0], [0.2, 0.34, 0.21]);
    } else {
      b.add(leg, TAPER(1.3), pants, [s * 0.1, 0.69, 0], [0.135, 0.46, 0.155]);
      b.add(shin, TAPER(1.3), pants, [s * 0.1, 0.33, 0], [0.115, 0.36, 0.125]);
      b.as(0.5, () => b.add(shin, TAPER(1.15), boots, [s * 0.1, 0.18, 0], [0.13, 0.26, 0.145]));
    }
    if (d.stripe) { // down the outer seam
      const wide = d.trousers === 'wide';
      b.box(leg, d.stripe, [s * (wide ? 0.183 : 0.158), 0.69, 0], [0.018, 0.42, 0.04], [0, 0, s * (wide ? 0.05 : -0.035)]);
      if (wide) b.box(shin, d.stripe, [s * 0.19, 0.32, 0], [0.018, 0.32, 0.04], [0, 0, s * 0.03]);
    }
    b.as(0.5, () => b.box(s > 0 ? 'footL' : 'footR', boots, [s * 0.105, 0.045, 0.04], [0.12, 0.09, 0.25]));
    if (d.coatTo) {                       // coat tails hang on the legs, so that she can walk and sit in them
      b.add(leg, TAPER(0.74, 10), coat, [s * 0.095, 0.71, -0.01], [0.255, 0.46, 0.3]);
      if (d.coatTo < 0.45) b.add(shin, TAPER(0.9, 10), coat, [s * 0.1, (0.52 + d.coatTo) / 2, -0.015], [0.285, 0.52 - d.coatTo, 0.33]);
      if (d.trim) b.cyl(d.coatTo < 0.45 ? shin : leg, d.trim, [s * 0.0975, d.coatTo < 0.45 ? d.coatTo + 0.02 : 0.5, -0.012], [0.292, 0.035, 0.338], [0, 0, 0], 10);
    }
  }
  // hips, waist, chest, shoulders
  b.cyl('hips', d.coatTo ? coat : pants, [0, 0.91, 0], [0.35, 0.17, 0.23], [0, 0, 0], 10);
  b.cyl('hips', d.belt || DARK, [0, 0.995, 0], [0.335, 0.055, 0.235], [0, 0, 0], 10);
  b.box('hips', GOLD, [0, 0.995, 0.118], [0.06, 0.045, 0.012]);
  b.add('torso', TAPER(1.18, 10), coat, [0, 1.11, 0], [0.31, 0.2, 0.215]);
  b.add('torso', TAPER(1.08, 10), coat, [0, 1.28, 0], [0.366, 0.18, 0.25]);
  b.ball('torso', coat, [0, 1.365, 0], [0.5, 0.15, 0.255]);
  if (d.front) b.box('torso', d.front, [0, 1.22, 0.112], [0.13, 0.34, 0.03], [-0.06, 0, 0]);
  if (d.buttons) for (const s of [1, -1]) for (let i = 0; i < 3; i++) b.box('torso', d.buttons, [s * 0.075, 1.1 + i * 0.09, 0.122], [0.026, 0.026, 0.02]);
  if (d.tie !== null) b.box('torso', d.tie || accent, [0, 1.3, 0.13], [0.055, 0.17, 0.02], [-0.06, 0, 0]);
  for (const s of [1, -1]) b.box('torso', d.collar || WHITE, [s * 0.062, 1.405, 0.095], [0.1, 0.05, 0.06], [0, 0, s * 0.5]);
  // tailoring: lapels, breast pockets, shoulder boards; `line` is the colour of her piping
  const line = d.line || accent;
  for (const s of [1, -1]) {
    if (d.lapels) b.box('torso', d.lapels, [s * 0.075, 1.27, 0.122], [0.05, 0.19, 0.02], [-0.06, 0, s * 0.3]);
    if (d.pockets) {
      b.box('torso', d.pockets, [s * 0.118, 1.235, 0.108], [0.075, 0.075, 0.02], [0, s * 0.35, 0]);
      b.box('torso', line, [s * 0.118, 1.272, 0.112], [0.082, 0.018, 0.02], [0, s * 0.35, 0]);
    }
    if (d.boards) {
      b.box('torso', d.boards, [s * 0.19, 1.437, 0], [0.13, 0.018, 0.085], [0, 0, -s * 0.22]);
      b.box('torso', GOLD, [s * 0.215, 1.442, 0], [0.022, 0.018, 0.088], [0, 0, -s * 0.22]);
    }
  }
  b.cyl('torso', skin, [0, 1.44, 0], [0.1, 0.09, 0.1]);
  for (const [arm, fore, s] of [['armL', 'foreL', 1], ['armR', 'foreR', -1]]) {
    b.ball(arm, bare ? skin : coat, [s * 0.235, 1.355, 0], [0.145 * aw, 0.15, 0.15 * aw]);
    b.add(arm, TAPER(1.2), bare ? skin : coat, [s * 0.248, 1.22, 0], [0.095 * aw, 0.28, 0.105 * aw]);
    b.add(fore, TAPER(1.2), d.sleeves ? skin : coat, [s * 0.25, 0.985, 0], [0.08 * aw, 0.24, 0.088 * aw]);
    if (!d.sleeves) b.cyl(fore, d.cuffs || accent, [s * 0.25, 0.895, 0], [0.1, 0.05, 0.105]);
    for (let i = 0; i < (d.rings || 0); i++) b.cyl(fore, line, [s * 0.25, 0.94 + i * 0.03, 0], [0.098, 0.014, 0.104]); // rank, on the sleeve
    if (d.sleeves === 'rolled') b.cyl(fore, coat, [s * 0.25, 1.085, 0], [0.115, 0.055, 0.12]);
    if (bare) b.ball(fore, skin, [s * 0.25, 1.09, 0], [0.098 * aw, 0.11, 0.108 * aw]); // elbow
    b.ball(fore, d.gloves || skin, [s * 0.25, 0.83, 0.005], [0.085 * aw, 0.11, 0.095 * aw]);
  }
  // head and face
  b.ball('head', skin, [0, 1.585, 0], [0.245, 0.27, 0.235]);
  for (const s of [1, -1]) {
    b.box('head', WHITE, [s * 0.051, 1.564, 0.106], [0.05, 0.046, 0.014], [0, s * 0.3, 0]);
    b.box('head', d.eyes, [s * 0.049, 1.563, 0.109], [0.025, 0.036, 0.013], [0, s * 0.2, 0]);
    b.box('head', DARK, [s * 0.052, 1.59, 0.106], [0.05, 0.006, 0.014], [0, s * 0.3, 0]); // lashes
    b.box('head', d.hair, [s * 0.054, 1.627, 0.1], [0.04, 0.007, 0.012], [0, s * 0.3, s * ((d.brow || 0) * 0.35 - 0.08)]);
    b.ball('head', skin, [s * 0.124, 1.565, -0.005], [0.03, 0.065, 0.045]); // ears
  }
  b.box('head', skin, [0, 1.54, 0.115], [0.016, 0.02, 0.016], [-0.25, 0, 0]); // nose
  b.box('head', d.lips, [0, 1.502, 0.1], [0.05, 0.013, 0.014]);
  b.as(0.4, () => hair(b, d));
  hat(b, d);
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

// Locks over the brow: x, y, width, height, tilt.
const FRINGES = {
  even: [[-0.072, 1.668, 0.085, 0.05, 0.25], [0.005, 1.68, 0.08, 0.05, 0], [0.077, 1.668, 0.085, 0.05, -0.25]],
  blunt: [[-0.082, 1.652, 0.056, 0.066, 0], [-0.028, 1.655, 0.052, 0.07, 0], [0.028, 1.655, 0.052, 0.07, 0], [0.082, 1.652, 0.056, 0.066, 0]],
  swept: [[-0.09, 1.668, 0.06, 0.06, 0.5], [-0.02, 1.672, 0.11, 0.05, 0.28], [0.065, 1.65, 0.1, 0.055, 0.42]],
  parted: [[-0.07, 1.665, 0.11, 0.045, 0.6], [0.07, 1.665, 0.11, 0.045, -0.6]],
  back: [[-0.06, 1.69, 0.1, 0.03, 0.2], [0.06, 1.69, 0.1, 0.03, -0.2]],
};

function hair(b, d) {
  const c = d.hair;
  b.add('head', DOME(), c, [0, 1.612, -0.014], [0.29, 0.28, 0.285], [-0.25, 0, 0]);
  b.ball('head', c, [0, 1.58, -0.06], [0.275, 0.25, 0.2]);
  for (const [x, y, w, h, r] of FRINGES[d.fringe] || []) b.box('head', c, [x, y, 0.108 - Math.abs(x) * 0.12], [w, h, 0.034], [0, x * 2.5, r]);
  switch (d.hairStyle) {
    case 'long': // straight, to the waist
      b.add('head', TAPER(0.75), c, [0, 1.36, -0.135], [0.31, 0.44, 0.12], [0.08, 0, 0]);
      for (const s of [1, -1]) {
        b.box('head', c, [s * 0.138, 1.5, 0.015], [0.04, 0.25, 0.08]);
        b.add('head', TAPER(1.5), c, [s * 0.09, 1.24, -0.15], [0.1, 0.3, 0.08], [0.08, 0, s * 0.08]); // ends in locks, not in a slab
      }
      break;
    case 'ponytail': // high and very long, sweeping out behind her
      b.ball('head', d.accent, [0, 1.71, -0.13], [0.11, 0.11, 0.11]);
      b.add('head', TAPER(0.8), c, [0, 1.6, -0.25], [0.14, 0.26, 0.12], [0.7, 0, 0]);
      b.add('head', TAPER(1.9), c, [0, 1.33, -0.33], [0.08, 0.42, 0.09], [0.05, 0, 0]);
      for (const s of [1, -1]) b.box('head', c, [s * 0.128, 1.54, 0.05], [0.035, 0.17, 0.05]);
      break;
    case 'streamed': // tied at the nape and swept back, as if at forty knots
      b.ball('head', d.accent, [0, 1.53, -0.165], [0.09, 0.09, 0.08]);
      b.add('head', TAPER(0.8), c, [0, 1.49, -0.27], [0.13, 0.2, 0.09], [-1.95, 0, 0]);
      b.add('head', TAPER(0.25), c, [0, 1.4, -0.44], [0.13, 0.26, 0.08], [-2.15, 0, 0]);
      for (const s of [1, -1]) b.box('head', c, [s * 0.128, 1.56, 0.02], [0.03, 0.13, 0.08]);
      break;
    case 'bun':
      b.ball('head', c, [0, 1.745, -0.09], [0.16, 0.15, 0.15]);
      b.cyl('head', GOLD, [0, 1.75, -0.09], [0.014, 0.27, 0.014], [0, 0, 1.15], 5);
      break;
    case 'bob':
      for (const s of [1, -1]) b.add('head', TAPER(0.85), c, [s * 0.115, 1.545, -0.015], [0.1, 0.21, 0.21], [0, 0, s * 0.06]);
      b.add('head', TAPER(0.85), c, [0, 1.52, -0.09], [0.3, 0.17, 0.15]);
      break;
    case 'wavy': // wide waves to the shoulders
      for (let i = 0; i < 3; i++) for (const s of [1, -1]) b.ball('head', c, [s * (0.14 + (i % 2) * 0.03), 1.585 - i * 0.095, -0.045], [0.14, 0.15, 0.15]);
      b.ball('head', c, [0, 1.42, -0.12], [0.3, 0.27, 0.15]);
      break;
    case 'spiky':
      for (let i = -2; i <= 2; i++) b.add('head', TAPER(0), c, [i * 0.075, 1.755 - Math.abs(i) * 0.03, -0.02], [0.12, 0.17, 0.12], [-0.3, 0, -i * 0.38]);
      for (let i = -1; i <= 1; i++) b.add('head', TAPER(0), c, [i * 0.09, 1.66, -0.13], [0.13, 0.2, 0.12], [-1.2, -i * 0.4, 0]);
      break;
    case 'braids':
      for (const s of [1, -1]) for (let i = 0; i < 5; i++) b.ball('head', i === 4 ? d.accent : c, [s * (0.135 + i * 0.004), 1.53 - i * 0.048, 0.04 + i * 0.012], [0.078 - i * 0.006, 0.085, 0.07]);
      break;
    default: // short
      for (const s of [1, -1]) b.box('head', c, [s * 0.122, 1.6, -0.02], [0.035, 0.09, 0.13]);
      b.add('head', TAPER(1.3), c, [0, 1.475, -0.1], [0.19, 0.1, 0.09], [0.1, 0, 0]); // nape
  }
}

function hat(b, d) {
  const top = d.hatColor || d.coat;
  switch (d.hat) {
    case 'peaked': {
      const k = d.capScale || 1; // a smaller cap shows more of the face, and sits lower
      b.within([0, (k - 1) * 0.1, 0], [0, 0, 0], () => {
      b.cyl('head', d.hatBand || DARK, [0, 1.705, -0.01], [0.27 * k, 0.05, 0.275 * k], [-0.08, 0, 0], 10);
      b.add('head', TAPER(1.12, 10), top, [0, 1.757, -0.02], [0.33 * k, 0.065, 0.335 * k], [-0.12, 0, 0]);
      b.box('head', DARK, [0, 1.703, 0.132], [0.17, 0.018, 0.05], [0.2, 0, 0]);
      b.box('head', GOLD, [0, 1.735, 0.143], [0.06, 0.06, 0.02]);
      });
      break;
    }
    case 'beret':
      b.ball('head', top, [0.04, 1.74, -0.045], [0.35, 0.12, 0.32], [-0.2, 0, -0.2]);
      b.box('head', GOLD, [-0.06, 1.735, 0.105], [0.045, 0.045, 0.02]);
      break;
    case 'sailor': // round cap, ribbons behind
      b.cyl('head', d.accent, [0, 1.7, -0.012], [0.265, 0.05, 0.27], [-0.1, 0, 0], 10);
      b.add('head', TAPER(1.1, 10), WHITE, [0, 1.748, -0.02], [0.3, 0.06, 0.305], [-0.1, 0, 0]);
      for (const s of [1, -1]) b.box('head', d.accent, [s * 0.035, 1.6, -0.18], [0.035, 0.2, 0.012], [0.2, 0, s * 0.15]);
      break;
    case 'field': // soft field cap
      b.cyl('head', top, [0, 1.71, -0.012], [0.285, 0.1, 0.29], [-0.06, 0, 0], 10);
      b.add('head', DOME(), top, [0, 1.75, -0.015], [0.27, 0.1, 0.275]);
      b.box('head', d.hatBand || top, [0, 1.7, 0.138], [0.17, 0.02, 0.06], [0.1, 0, 0]);
      if (d.hatBand) b.cyl('head', d.hatBand, [0, 1.69, -0.012], [0.292, 0.03, 0.297], [-0.06, 0, 0], 10);
      break;
    case 'goggles': // pushed up on the forehead
      b.cyl('head', DARK, [0, 1.69, -0.005], [0.29, 0.035, 0.29], [-0.12, 0, 0], 10);
      for (const s of [1, -1]) {
        b.cyl('head', RED, [s * 0.062, 1.71, 0.135], [0.1, 0.045, 0.1], [1.2, 0, 0]);
        b.cyl('head', GLASS, [s * 0.062, 1.716, 0.155], [0.074, 0.02, 0.074], [1.2, 0, 0]);
      }
      break;
    case 'headset': // the band rides over the crown; the pads sit by the ears, clear of the eyes
      b.add('head', RING(), DARK, [0, 1.7, -0.02], [0.3, 0.34, 0.22]);
      for (const s of [1, -1]) b.ball('head', DARK, [s * 0.15, 1.59, -0.02], [0.065, 0.1, 0.1]);
      b.box('head', DARK, [0.1, 1.52, 0.09], [0.012, 0.012, 0.13], [0.2, -0.6, 0]);
      break;
    case 'band': // cloth tied round the brow, ends loose
      b.cyl('head', WHITE, [0, 1.665, -0.01], [0.287, 0.045, 0.287], [-0.1, 0, 0], 10);
      b.ball('head', RED, [0, 1.68, 0.135], [0.05, 0.05, 0.025]);
      for (const s of [1, -1]) b.box('head', WHITE, [s * 0.05, 1.6, -0.17], [0.045, 0.17, 0.015], [0.25, 0, s * 0.3]);
      break;
  }
}

// ---------- the fleet: one design per ship ----------
// `height` scales her, `bulk` widens her; `coatTo` is the hem of a long coat (metres above the floor).
const BASE = { skin: '#efc49d', hair: '#2b2320', hairStyle: 'short', fringe: 'even', eyes: '#4a3326', lips: '#b5655c', coat: '#5b6673', pants: '#2f3742', boots: '#1d2025', accent: '#4488aa', hat: null, height: 1, bulk: 1 };

export const DESIGNS = {
  // Flagship: navy greatcoat, crimson cape, white cap. Her pagoda mast towers behind her, with the bent forward funnel.
  nagato: { lapels: '#3b4770', rings: 3, line: GOLD, skin: '#eebf98', eyes: '#7a3b22', fringe: 'swept', brow: 0.22, coat: '#2b3553', pants: '#20273c', accent: RED, hair: '#1d1b26', hairStyle: 'long', hat: 'peaked', hatColor: WHITE, hatBand: RED, capScale: 0.8, coatTo: 0.36, trim: GOLD, buttons: GOLD, height: 1.05, gloves: WHITE, cuffs: GOLD, stance: 'behind',
    gear(b) {
      b.add('torso', TAPER(0.62, 8), RED, [0, 0.98, -0.15], [0.74, 0.86, 0.17], [0.1, 0, 0]); // cape
      for (const s of [1, -1]) {
        b.ball('torso', '#3b4770', [s * 0.225, 1.33, -0.02], [0.22, 0.09, 0.24]); // shoulder cape, in the coat's cloth: red there read as fists
        b.box('torso', GOLD, [s * 0.27, 1.36, -0.01], [0.12, 0.025, 0.14]);
        turret(b, 'torso', [s * 0.47, 1.08, -0.26], 2, 1.05);
        b.box('torso', HULL, [s * 0.3, 1.06, -0.26], [0.3, 0.06, 0.08]);
      }
      const tiers = [0.34, 0.24, 0.36, 0.22, 0.3, 0.18, 0.24]; // the pagoda: platforms wide and narrow
      tiers.forEach((w, i) => b.box('torso', i % 2 ? GUN : HULL, [0, 1.36 + i * 0.105, -0.3], [w, 0.1, 0.17 - i * 0.01]));
      b.cyl('torso', DARK, [0, 2.13, -0.3], [0.025, 0.2, 0.025], [0, 0, 0], 5);
      b.cyl('torso', STEEL, [0, 1.95, -0.3], [0.03, 0.36, 0.03], [0, 0, Math.PI / 2], 6);
      funnel(b, 'torso', [0, 1.3, -0.44], 0.4, 0.16, [-0.55, 0, 0]);
    } },
  // The largest: short purple coat, a triple 46 cm turret out at each shoulder, gold chrysanthemum, tall raked funnel.
  yamato: { lapels: '#5d3580', boards: '#5d3580', rings: 2, line: GOLD, skin: '#f3cfae', eyes: '#6b4a86', fringe: 'parted', brow: 0.02, lips: '#b04a5a', coat: '#7a4a9e', pants: '#3d2754', accent: '#f0b8d8', hair: '#23262e', hairStyle: 'short', coatTo: 0.5, trim: GOLD, belt: GOLD, tie: null, front: WHITE, height: 1.12, boots: '#4a2f55', cuffs: GOLD,
    gear(b) {
      b.box('torso', DECK, [0, 1.27, -0.2], [0.42, 0.5, 0.12]);
      for (const s of [1, -1]) {
        b.box('torso', HULL, [s * 0.32, 1.42, -0.2], [0.36, 0.09, 0.14]);
        turret(b, 'torso', [s * 0.47, 1.5, -0.26], 3, 1.3);
      }
      funnel(b, 'torso', [0, 1.62, -0.36], 0.55, 0.19, [-0.38, 0, 0], STEEL);
      b.ball('torso', GOLD, [0, 1.32, 0.135], [0.13, 0.13, 0.045]);
      b.ball('head', GOLD, [0.125, 1.68, 0.06], [0.07, 0.07, 0.05]);
    } },
  // Her sister, a dock hand: bare arms, braces, dark grey spikes of hair; one enormous triple turret on the left shoulder.
  musashi: { stripe: '#3f2560', skin: '#c98f62', eyes: '#a8641e', fringe: 'back', brow: 0.28, lips: '#8f4a3c', coat: '#ece2cc', pants: '#5b3a7e', accent: '#6c3483', hair: '#4a4f5a', hairStyle: 'spiky', sleeves: 'none', arm: 1.22, tie: null, collar: '#ece2cc', trousers: 'wide', boots: '#6b4526', gloves: '#6b4526', height: 1.09, bulk: 1.08, stance: 'akimbo',
    gear(b) {
      b.box('torso', HULL, [0.32, 1.36, -0.27], [0.36, 0.32, 0.2]);
      turret(b, 'torso', [0.42, 1.55, -0.32], 3, 1.9); // high behind the shoulder, clear of the arm
      for (const s of [1, -1]) {
        b.box('torso', '#4a2f1c', [s * 0.1, 1.21, 0.118], [0.045, 0.38, 0.03], [-0.05, 0, 0]);
        b.box('torso', '#4a2f1c', [s * 0.1, 1.21, -0.118], [0.045, 0.38, 0.03], [0.05, 0, 0]);
        b.box('hips', '#8a5a30', [s * 0.13, 0.9, 0.12], [0.11, 0.13, 0.06]);
      }
      funnel(b, 'torso', [-0.12, 1.35, -0.24], 0.42, 0.15, [-0.38, 0, 0], STEEL);
      b.within([-0.2, 0.83, 0.0], [0.12, 0, 0], () => { // a maul in the belt
        b.cyl('hips', DECK, [0, 0, 0], [0.035, 0.4, 0.035], [0, 0, 0], 6);
        b.box('hips', GUN, [0, -0.2, 0], [0.09, 0.09, 0.17]);
      });
    } },
  // Nagato's steady partner: short red jacket, cream trousers; all four turrets low at the hips, like a broad skirt of steel.
  mutsu: { boards: '#7c2119', rings: 2, line: GOLD, stripe: '#b23a2e', skin: '#f0c4a0', eyes: '#4f7a4a', fringe: 'swept', brow: 0.05, lips: '#c0453f', coat: '#b23a2e', pants: '#efe3c6', accent: '#7c2119', hair: '#8a4a24', hairStyle: 'bob', hat: 'peaked', hatColor: '#b23a2e', hatBand: '#efe3c6', buttons: GOLD, boots: '#5a2a20', height: 1.01, tie: '#efe3c6',
    gear(b) {
      b.cyl('hips', HULL, [0, 0.96, -0.06], [0.66, 0.08, 0.4], [0, 0, 0], 10);
      for (const s of [1, -1]) {
        turret(b, 'hips', [s * 0.45, 0.98, 0.0], 2, 1.65, { yaw: s * 0.25 });
        turret(b, 'hips', [s * 0.36, 0.94, -0.27], 2, 1.5, { yaw: s * 0.9 });
      }
      funnel(b, 'torso', [0, 1.22, -0.22], 0.44, 0.17, [-0.1, 0, 0], HULL, '#efe3c6');
    } },
  // Takao class: the bridge like a castle fills her back, with its joined funnel. Beret, auburn hair, lookout's glasses.
  atago: { lapels: '#26313f', boards: '#26313f', stripe: '#3a4a5e', skin: '#eec09a', eyes: '#2f6f8f', fringe: 'swept', brow: 0.08, lips: '#b8433e', coat: '#3a4a5e', pants: '#f0f3f7', accent: '#f2c14e', hair: '#8c3b26', hairStyle: 'short', hat: 'beret', hatColor: '#1d2025', boots: '#2a2f38', cuffs: WHITE, height: 1.03, stance: 'hip',
    gear(b) {
      b.box('torso', HULL, [0, 1.3, -0.27], [0.52, 0.62, 0.2]);
      b.box('torso', PLATE, [0, 1.56, -0.26], [0.7, 0.12, 0.25]);
      b.box('torso', GLASS, [0, 1.655, -0.26], [0.6, 0.06, 0.23]);
      b.box('torso', PLATE, [0, 1.75, -0.27], [0.64, 0.12, 0.23]);
      b.box('torso', HULL, [0, 1.87, -0.28], [0.36, 0.13, 0.17]);
      b.cyl('torso', STEEL, [0, 1.96, -0.28], [0.045, 0.5, 0.045], [0, 0, Math.PI / 2], 6);
      funnel(b, 'torso', [0, 1.35, -0.46], 0.5, 0.17, [-0.5, 0, 0]);
      for (const s of [1, -1]) {
        turret(b, 'hips', [s * 0.33, 0.95, -0.12], 2, 1.15, { yaw: s * 0.35 });
        b.cyl('torso', DARK, [s * 0.045, 1.17, 0.165], [0.075, 0.12, 0.075], [1.4, 0, 0]);
      }
    } },
  // Agano class: slim, mustard shirt over black trousers, hair up; her floatplane rides its catapult off her left shoulder.
  yahagi: { pockets: '#9a6f24', line: '#7d581b', skin: '#e6b48a', eyes: '#3f5a6b', fringe: 'parted', brow: 0.18, coat: '#b8862e', pants: '#2e2a24', accent: '#ffd257', hair: '#1c2733', hairStyle: 'bun', hat: 'headset', sleeves: 'rolled', boots: '#1f1b16', tie: '#2e2a24', collar: '#2e2a24', height: 1.0, bulk: 0.94,
    gear(b) {
      b.box('torso', HULL, [0, 1.35, -0.2], [0.16, 0.5, 0.1]);
      b.box('torso', HULL, [0.2, 1.34, -0.24], [0.44, 0.1, 0.12]);
      b.box('torso', GUN, [0.36, 1.34, -0.32], [0.1, 0.12, 0.26]); // the catapult's arm, holding the plane
      b.within([0.4, 1.5, -0.42], [-0.12, -0.35, 0.14], () => { // her plane rides the catapult off her left shoulder, clear of her hair
        b.box('torso', GUN, [0, -0.12, 0], [0.07, 0.06, 0.66]);
        b.cyl('torso', '#dfe4c4', [0, 0.05, 0], [0.12, 0.56, 0.12], [Math.PI / 2, 0, 0]);
        b.ball('torso', DARK, [0, 0.05, 0.28], [0.13, 0.13, 0.1]);
        b.box('torso', '#dfe4c4', [0, 0.02, 0.1], [1.06, 0.025, 0.17]);
        b.box('torso', '#dfe4c4', [0, 0.17, 0.11], [0.9, 0.025, 0.15]);
        for (const s of [1, -1]) {
          b.cyl('torso', RED, [s * 0.36, 0.187, 0.11], [0.12, 0.012, 0.12], [0, 0, 0], 10);
          b.box('torso', '#ffd257', [s * 0.3, 0.02, 0.187], [0.42, 0.03, 0.02]);
          b.box('torso', GUN, [s * 0.3, 0.095, 0.1], [0.018, 0.14, 0.018]);
        }
        b.box('torso', '#dfe4c4', [0, 0.06, -0.26], [0.32, 0.02, 0.1]);
        b.box('torso', RED, [0, 0.13, -0.27], [0.02, 0.15, 0.1]);
        b.add('torso', TAPER(0.4), '#b9c2a0', [0, -0.05, 0.08], [0.09, 0.46, 0.08], [Math.PI / 2, 0, 0]);
      });
      for (const s of [1, -1]) turret(b, 'hips', [s * 0.29, 0.93, 0.02], 2, 1.05);
      for (let i = 0; i < 4; i++) b.cyl('hips', GUN, [0, 0.84 + (i % 2) * 0.075, -0.17 - (i >> 1) * 0.075], [0.07, 0.62, 0.07], [0, 0, Math.PI / 2 - 0.12], 6);
    } },
  // Kagero class, the lucky one: white sailor's work dress, an orange lifebuoy slung round her, a signal flag flying.
  yukikaze: { stripe: WHITE, skin: '#f2c8a4', eyes: '#2f62a8', brow: 0.0, coat: '#fbfcfd', pants: '#27508c', accent: '#27508c', collar: '#27508c', hair: '#6b4128', hairStyle: 'short', hat: 'sailor', cuffs: '#27508c', tie: RED, trousers: 'wide', boots: '#f0f0ec', height: 1.02, bulk: 1.04, front: '#27508c', buttons: GOLD,
    gear(b) {
      b.box('torso', '#27508c', [0, 1.34, -0.135], [0.36, 0.2, 0.02]);
      b.within([0, 1.06, 0], [0, 0, -0.72], () => { // the lifebuoy, from her right shoulder to her left hip
        b.add('torso', RING(), '#ff6b2b', [0, 0, 0], [0.8, 0.72, 0.85], [Math.PI / 2, 0, 0]);
        for (let i = 0; i < 4; i++) {
          const a = Math.PI / 4 + i * Math.PI / 2;
          b.box('torso', WHITE, [Math.cos(a) * 0.32, 0, Math.sin(a) * 0.29], [0.13, 0.1, 0.19], [0, -a, 0]);
        }
      });
      funnel(b, 'torso', [0.09, 1.42, -0.24], 0.3, 0.11, [-0.2, 0, 0], STEEL, WHITE);
      funnel(b, 'torso', [-0.09, 1.36, -0.24], 0.26, 0.11, [-0.2, 0, 0], STEEL, WHITE);
      b.cyl('torso', DARK, [0.23, 1.66, -0.2], [0.018, 0.66, 0.018], [0, 0, -0.12], 5);
      b.within([0.42, 1.88, -0.2], [0, 0, -0.12], () => {
        b.box('torso', '#2f6fd0', [0, 0, 0], [0.3, 0.19, 0.014]);
        b.box('torso', WHITE, [0, 0, 0], [0.16, 0.09, 0.02]);
      });
      turret(b, 'hips', [-0.3, 0.92, 0.0], 2, 1.0);
    } },
  // Forty knots and fifteen torpedo tubes: mint windbreaker, streaming hair and scarf, three quintuple mounts upright on her back.
  shimakaze: { stripe: '#43e0bd', pockets: '#2fbf9f', line: WHITE, skin: '#e9bb92', eyes: '#1f8f7a', fringe: 'swept', brow: 0.2, coat: '#43e0bd', pants: '#22303a', accent: WHITE, collar: WHITE, hair: '#e3c98f', hairStyle: 'streamed', hat: 'goggles', front: '#22303a', cuffs: '#22303a', tie: null, height: 0.98, bulk: 0.95, boots: WHITE, stance: 'ready',
    gear(b) {
      for (const [x, y] of [[-0.34, 1.16], [0.34, 1.16], [0, 0.86]]) { // three quintuple mounts, muzzles to the sky
        b.box('torso', HULL, [x, y - 0.06, -0.27], [0.24, 0.2, 0.1]);
        b.box('torso', PLATE, [x, y + 0.16, -0.27], [0.25, 0.05, 0.07]); // clamp: one mount, not a comb
        for (let i = 0; i < 5; i++) {
          const dx = x + (i - 2) * 0.046;
          b.cyl('torso', '#5d6771', [dx, y + 0.04, -0.27], [0.042, 0.46, 0.042], [0, 0, 0], 5);
          b.cyl('torso', RED, [dx, y + 0.29, -0.27], [0.044, 0.05, 0.044], [0, 0, 0], 5);
        }
      }
      b.cyl('torso', WHITE, [0, 1.42, 0], [0.24, 0.08, 0.22], [0, 0, 0], 10); // scarf, both ends trailing back over her shoulder
      b.box('torso', WHITE, [0.07, 1.3, -0.36], [0.09, 0.26, 0.03], [0.3, 0, 0.25]);
      b.box('torso', WHITE, [0.12, 1.1, -0.42], [0.08, 0.22, 0.03], [0.4, 0, 0.25]);
    } },
  // First fleet carrier of her line: one long flight deck, island to PORT, one great funnel turned down.
  akagi: { pockets: '#b84515', line: '#43302a', stripe: '#d9541e', skin: '#efc6a2', eyes: '#5a2f22', fringe: 'blunt', brow: 0.06, lips: '#b23a34', coat: '#d9541e', pants: '#43302a', accent: '#43302a', hair: '#1b1719', hairStyle: 'long', hat: 'band', trousers: 'wide', cuffs: WHITE, tie: WHITE, height: 1.04,
    gear(b) {
      deck(b, [0, 1.36, -0.34], [-0.28, 0, 0], 0.66, 1.0, { dashes: 9 }); // one long deck, leaning back over her shoulders
      island(b, [0.4, 1.5, -0.2], 1.15);
      b.box('torso', HULL, [-0.36, 1.42, -0.33], [0.2, 0.2, 0.2]);
      b.within([-0.5, 1.28, -0.33], [0, 0, -0.75], () => {
        b.cyl('torso', STEEL, [0, 0, 0], [0.2, 0.4, 0.25], [0, 0, 0], 10);
        b.cyl('torso', DARK, [0, -0.19, 0], [0.22, 0.07, 0.27], [0, 0, 0], 10);
      });
    } },
  // Late-war camouflage: her deck in green splinters slung aslant like a surfboard, island and twin funnels to starboard.
  zuikaku: { pockets: '#5a7d33', line: '#3d5230', skin: '#dca678', eyes: '#5f7a2c', fringe: 'parted', brow: 0.12, coat: '#6d9440', pants: '#3d5230', accent: '#ff9a2e', hair: '#5b3520', hairStyle: 'braids', hat: 'field', hatColor: '#4d6f2e', hatBand: '#ff9a2e', cuffs: '#3d5230', front: '#a9c46c', height: 1.0,
    gear(b) {
      b.within([0, 1.3, -0.25], [0, 0, -0.72], () => {
        deck(b, [0, 0, 0], [0, 0, 0], 0.42, 1.62, { hull: '#4b6040', face: '#86ab50', camo: ['#2f4d2a', '#c5cf8e'], dashes: 7 });
        island(b, [-0.26, 0.42, 0], 0.95, '#6b8560');
        for (const y of [0.12, -0.08]) {
          b.cyl('torso', STEEL, [-0.28, y, 0], [0.11, 0.2, 0.13], [0, 0, -1.1]);
          b.cyl('torso', DARK, [-0.36, y - 0.04, 0], [0.12, 0.045, 0.14], [0, 0, -1.1]);
        }
      });
      b.cyl('torso', '#ff9a2e', [0, 1.42, 0], [0.22, 0.07, 0.21], [0, 0, 0], 10); // neckerchief
      b.box('torso', '#ff9a2e', [0, 1.34, 0.14], [0.09, 0.13, 0.03]);
    } },
  // Built on a battleship's hull: pale coat to the ankles, dark grey bob, her armoured deck raised on her back, funnel canted out.
  shinano: { lapels: '#b9c8e2', rings: 2, skin: '#f4d6bc', eyes: '#4a68a8', fringe: 'blunt', brow: -0.04, lips: '#a8606a', coat: '#dfe8f6', pants: '#7283a3', accent: '#5a78b8', collar: '#5a78b8', hair: '#3a4150', hairStyle: 'bob', hat: 'peaked', hatColor: '#5a78b8', hatBand: WHITE, capScale: 0.84, coatTo: 0.2, trim: '#5a78b8', buttons: '#5a78b8', cuffs: '#5a78b8', belt: '#5a78b8', gloves: '#5a78b8', height: 1.08, stance: 'clasped',
    gear(b) {
      deck(b, [0, 1.42, -0.36], [-0.3, 0, 0], 0.5, 1.2, { hull: '#4c5f86', face: '#8b9bbb', dashes: 7 }); // her armoured deck, raised on the back, clear of the shoulders
      b.box('torso', '#4c5f86', [-0.33, 1.46, -0.32], [0.36, 0.26, 0.2]); // the sponson that carries island and funnel
      island(b, [-0.32, 1.7, -0.29], 1.05, '#c3cfe4');
      funnel(b, 'torso', [-0.48, 1.66, -0.3], 0.36, 0.14, [0, 0, 0.42], '#c3cfe4');
      for (const s of [1, -1]) b.box('torso', '#5a78b8', [s * 0.225, 1.432, 0], [0.12, 0.025, 0.13]);
    } },
};

// ---------- one accessory each, from the life of the real ship ----------
// Sources are given with each; "less certain" marks what we could not confirm for that very ship.
const ACCESSORIES = {
  // A bale of rice: Nagato carried relief supplies to the survivors of the Great Kanto earthquake, 1923.
  // Source: Wikipedia, "Japanese battleship Nagato". Less certain: that rice was among her own cargo (it was in the general relief).
  nagato(b) {
    b.cyl('hips', '#dcbc72', [-0.25, 0.93, 0.13], [0.19, 0.27, 0.19], [0, 0, Math.PI / 2], 10);
    for (const x of [-0.33, -0.25, -0.17]) b.cyl('hips', '#7a5426', [x, 0.93, 0.13], [0.202, 0.022, 0.202], [0, 0, Math.PI / 2], 10);
  },
  // A bottle of ramune, the marble in its neck: Yamato reportedly had equipment aboard to make ramune.
  // Source: trafficnews.jp/post/87863 (Yamato-class fittings); City of Hiroshima, "Yamato Ramune Soda".
  yamato(b) {
    b.as(1, () => {
      b.cyl('hips', '#7fd6d8', [0.12, 0.95, 0.185], [0.085, 0.16, 0.085]);
      b.cyl('hips', '#7fd6d8', [0.12, 1.06, 0.185], [0.05, 0.08, 0.05]);
      b.ball('hips', WHITE, [0.12, 1.045, 0.205], [0.042, 0.042, 0.042]);
      b.cyl('hips', '#2f6fd0', [0.12, 1.11, 0.185], [0.062, 0.03, 0.062]);
    });
    b.cyl('hips', WHITE, [0.12, 0.945, 0.185], [0.09, 0.06, 0.09]); // label
  },
  // A coil of hemp-palm rope: screens of it hid Musashi on her slipway at Nagasaki.
  // Source: trafficnews.jp/post/573161 (palm-rope blinds round the slip).
  musashi(b) {
    for (const [y, k] of [[1.13, 0.94], [1.085, 0.94]]) b.within([0, y, 0], [0, 0, 0.66], () => b.add('torso', RING(), '#a9793f', [0, 0, 0], [0.84 * k, 0.72 * k, 0.4], [Math.PI / 2, 0, 0]));
  },
  // A radiation counter: steel raised from Mutsu's wreck, made before the atomic age, shields delicate radiation measurements.
  // Source: trafficnews.jp/post/134302 ("Mutsu iron").
  mutsu(b) {
    b.box('torso', '#4a2f1c', [0.02, 1.25, 0.135], [0.03, 0.42, 0.015], [-0.05, 0, -0.62]); // strap
    b.box('torso', '#f0c93a', [-0.11, 1.08, 0.18], [0.17, 0.13, 0.09]);
    b.cyl('torso', WHITE, [-0.13, 1.09, 0.228], [0.085, 0.012, 0.085], [Math.PI / 2, 0, 0], 10);
    b.box('torso', RED, [-0.122, 1.1, 0.237], [0.01, 0.045, 0.008], [0, 0, -0.5]);
    b.cyl('torso', DARK, [-0.11, 1.165, 0.18], [0.03, 0.14, 0.03], [0, 0, Math.PI / 2], 6); // probe, clipped on top
  },
  // A staff officer's gold cords: Atago was Vice-Admiral Kurita's flagship when she was lost, 23 October 1944.
  // Source: US Naval History and Heritage Command, H-Gram 038-1.
  atago(b) {
    for (const [x, y, z, h, r] of [[-0.185, 1.33, 0.115, 0.16, 0.12], [-0.135, 1.255, 0.14, 0.12, 1.15], [-0.155, 1.355, 0.125, 0.13, 0.75], [-0.085, 1.315, 0.145, 0.09, 1.2]]) b.cyl('torso', GOLD, [x, y, z], [0.026, h, 0.026], [0, 0, r], 6);
    for (const x of [-0.075, -0.045]) b.cyl('torso', GOLD, [x, 1.24, 0.155], [0.02, 0.09, 0.02], [0, 0, 0], 6); // the tagged ends
  },
  // A signal lamp: Yahagi led Destroyer Squadron 2 on the last sortie, April 1945, under Rear-Admiral Komura and Captain Hara.
  // Source: US Naval History and Heritage Command, H-Gram 044-3. The lamp itself is our symbol of that command.
  yahagi(b) {
    b.cyl('torso', PLATE, [0.09, 1.1, 0.185], [0.16, 0.13, 0.16], [Math.PI / 2, 0, 0], 10);
    b.cyl('torso', '#fff3b8', [0.09, 1.1, 0.254], [0.135, 0.014, 0.135], [Math.PI / 2, 0, 0], 10);
    for (const y of [-0.03, 0, 0.03]) b.box('torso', GUN, [0.09, 1.1 + y, 0.263], [0.13, 0.01, 0.01]); // shutter
    b.box('torso', DARK, [0.09, 1.2, 0.18], [0.05, 0.05, 0.03]);
  },
  // An anchor: Yukikaze came through the war, served China as Tan Yang, and her anchor is kept at Etajima.
  // Source: trafficnews.jp/post/114641.
  yukikaze(b) {
    b.within([-0.1, 0.8, 0.2], [0, 0, 0.12], () => {
      b.cyl('hips', GOLD, [0, 0, 0], [0.032, 0.24, 0.032], [0, 0, 0], 6);
      b.cyl('hips', GOLD, [0, 0.07, 0], [0.026, 0.14, 0.026], [0, 0, Math.PI / 2], 6);
      b.add('hips', RING(), GOLD, [0, 0.14, 0], [0.075, 0.075, 0.075]);
      for (const s of [1, -1]) b.box('hips', GOLD, [s * 0.05, -0.1, 0], [0.12, 0.032, 0.032], [0, 0, s * 0.6]);
    });
  },
  // A stopwatch: Shimakaze ran 40.9 knots on her trials, April 1943.
  // Source: Wikipedia, "Japanese destroyer Shimakaze (1942)".
  shimakaze(b) {
    for (const s of [1, -1]) b.box('torso', DARK, [s * 0.05, 1.29, 0.145], [0.012, 0.2, 0.012], [-0.05, 0, -s * 0.4]); // cord
    b.cyl('torso', GOLD, [0, 1.13, 0.16], [0.15, 0.035, 0.15], [Math.PI / 2, 0, 0], 12);
    b.cyl('torso', WHITE, [0, 1.13, 0.176], [0.12, 0.012, 0.12], [Math.PI / 2, 0, 0], 12);
    b.box('torso', RED, [0.014, 1.147, 0.185], [0.012, 0.055, 0.008], [0, 0, -0.65]);
    b.box('torso', GOLD, [0, 1.215, 0.16], [0.03, 0.03, 0.025]);
  },
  // Landing lamps, green and red: Japanese carriers guided their pilots down the glide path by light.
  // Source: trafficnews.jp/post/661278. Less certain: the colours, and Akagi's own fit; no source we read names her.
  akagi(b) {
    for (const [s, c] of [[1, '#2fdc86'], [-1, '#ff4433']]) {
      b.box('hips', DARK, [s * 0.12, 0.98, 0.16], [0.12, 0.13, 0.07]);
      b.cyl('hips', c, [s * 0.12, 0.98, 0.2], [0.095, 0.02, 0.095], [Math.PI / 2, 0, 0], 10);
      b.box('hips', GUN, [s * 0.12, 1.05, 0.185], [0.13, 0.018, 0.12]);
    }
  },
  // A 28-tube rocket launcher, the 12 cm anti-aircraft weapon put on carriers in 1944.
  // Source: navweaps.com, "12 cm AA Rocket". Six such launchers is the usual figure; eight (dewiki.de) is the outlier. One is drawn.
  zuikaku(b) {
    b.within([0.37, 0.98, -0.08], [-0.3, 0.12, 0], () => {
      b.box('hips', '#6b8560', [0, 0, 0], [0.27, 0.17, 0.24]);
      for (let i = 0; i < 28; i++) b.box('hips', DARK, [(i % 7 - 3) * 0.036, ((i / 7 | 0) - 1.5) * 0.038, 0.122], [0.024, 0.026, 0.01]);
      b.box('hips', GUN, [-0.08, -0.12, 0], [0.24, 0.07, 0.1]);
    });
  },
  // The handwheel of a watertight door: Shinano sailed with many of hers not yet fitted, and sank on 29 November 1944.
  // Source: Wikipedia, "Japanese aircraft carrier Shinano".
  shinano(b) {
    b.within([0.27, 0.93, 0.12], [0, 0.25, 0], () => {
      b.add('hips', RING(), RED, [0, 0, 0], [0.27, 0.27, 0.2]);
      for (const r of [0, Math.PI / 3, -Math.PI / 3]) b.box('hips', RED, [0, 0, 0], [0.21, 0.024, 0.024], [0, 0, r]);
      b.cyl('hips', GOLD, [0, 0, 0.012], [0.055, 0.04, 0.055], [Math.PI / 2, 0, 0], 6);
    });
  },
};

// A ship we do not know: the look of her role, in her colour.
const ROLE_STYLE = {
  flagship: { hat: 'peaked', hatColor: WHITE, coatTo: 0.36, turrets: 3, height: 1.05 },
  battleship: { hat: 'field', turrets: 3, height: 1.06 },
  'escort-lead': { hat: 'beret', turrets: 2, height: 1.02 },
  escort: { hat: 'headset', turrets: 2, height: 1 },
  destroyer: { hat: 'sailor', turrets: 1, height: 0.96 },
  carrier: { hat: 'band', deck: true, height: 1.03 },
};
const hash = s => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
const validColor = c => /^#[0-9a-f]{6}$/i.test(c || '');

function designFor(ship) {
  const key = String(ship.name || '').toLowerCase();
  if (Object.hasOwn(DESIGNS, key)) return { ...BASE, ...DESIGNS[key], accessory: ACCESSORIES[key] };
  const style = Object.hasOwn(ROLE_STYLE, ship.role) ? ROLE_STYLE[ship.role] : ROLE_STYLE.destroyer;
  const h = hash(key);
  const accent = validColor(ship.color) ? ship.color : '#48a9c9';
  return {
    ...BASE, accent, coat: '#' + new THREE.Color(accent).multiplyScalar(0.7).getHexString(), hatColor: accent,
    hair: ['#2b2320', '#6a4228', '#e0b45a', '#8a3b2a', '#e6e2da'][h % 5],
    hairStyle: ['short', 'bob', 'ponytail', 'bun', 'long', 'wavy'][(h >>> 3) % 6], ...style,
    gear(b) {
      const side = h & 1 ? 1 : -1;
      if (style.deck) { deck(b, [0, 1.3, -0.24], [0, 0, side * 0.2], 0.5, 1.1); island(b, [side * 0.23, 1.6, -0.24]); return; }
      turret(b, 'torso', [side * 0.42, 1.44, -0.12], 2, 1.5);
      b.box('torso', HULL, [side * 0.3, 1.38, -0.14], [0.26, 0.07, 0.14]);
      if (style.turrets > 1) turret(b, 'hips', [-side * 0.34, 0.95, -0.05], 2, 1.2);
      if (style.turrets > 2) turret(b, 'hips', [side * 0.34, 0.95, -0.05], 2, 1.2);
      funnel(b, 'torso', [0, 1.34, -0.24], 0.44, 0.15, [-0.3, 0, 0]);
    },
  };
}

// ---------- shared resources ----------
let material = null, users = 0;
const geometries = new Map(); // design key -> {geo, refs}

/** Lit like the rest, with a little light of her own: she must stay legible in the evening office.
 *  `shine` adds the sun's glint on metal, hair and boots: broad when low, tight when high. */
function createMaterial() {
  const m = new THREE.MeshLambertMaterial({ vertexColors: true });
  m.onBeforeCompile = shader => {
    shader.vertexShader = shader.vertexShader
      .replace('#include <common>', '#include <common>\nattribute float shine;\nvarying float vShine;')
      .replace('#include <begin_vertex>', '#include <begin_vertex>\n\tvShine = shine;');
    shader.fragmentShader = shader.fragmentShader
      .replace('#include <common>', '#include <common>\nvarying float vShine;')
      .replace('#include <emissivemap_fragment>', '#include <emissivemap_fragment>\n\ttotalEmissiveRadiance += diffuseColor.rgb * 0.16;')
      .replace('#include <lights_fragment_end>', `#include <lights_fragment_end>
	#if NUM_DIR_LIGHTS > 0
		float glint = pow(max(dot(geometryNormal, normalize(directionalLights[0].direction + geometryViewDir)), 0.0), mix(10.0, 36.0, vShine));
		reflectedLight.directDiffuse += directionalLights[0].color * mix(vec3(0.35), diffuseColor.rgb, 0.65) * glint * vShine * 0.4;
	#endif`);
  };
  return m;
}

function acquire(key, design) {
  let e = geometries.get(key);
  if (!e) {
    const b = new Builder();
    body(b, design);
    design.gear?.(b); design.accessory?.(b);
    geometries.set(key, e = { geo: b.build(), refs: 0 });
  }
  e.refs++;
  material ||= createMaterial();
  users++;
  return e.geo;
}
function release(key) {
  const e = geometries.get(key);
  if (e && --e.refs === 0) { e.geo.dispose(); geometries.delete(key); }
  if (--users === 0) { material.dispose(); material = null; }
}

// ---------- poses ----------
// A pose writes rotations (radians) on the upper bones (negative x swings a limb forward) and says where the hips
// and the feet are (`S`); the legs are then solved, so that a foot on the floor stays there whatever the body does.
const { sin, cos, abs, max, min, hypot, atan2, acos, PI } = Math;
const SIDES = [['L', 1], ['R', -1]];
const THIGH = 0.42, SHIN = 0.4, ANKLE = 0.08, UPPER = 0.26, FORE = 0.27; // lengths between the joints of BONES
const TOE_Z = 0.165, HEEL_Z = -0.085;                                       // ends of the sole, from the ankle: the foot rolls on them
const CHAIR = 0.42, KEYS = { y: 0.815, z: 0.42 };                           // metres: seat of the office chairs, hands on the keyboard
const clamp = (v, a, b) => min(b, max(a, v));
const smooth = k => k * k * (3 - 2 * k);

/** Angles of a two-bone limb (lengths a, c) that reaches `forward` and `down`: [swing of the first, bend of the second]. */
function reach(a, c, forward, down) {
  const d = clamp(hypot(forward, down), abs(a - c) + 1e-3, a + c - 1e-4);
  return [atan2(forward, down), acos(clamp((a * a + d * d - c * c) / (2 * a * d), -1, 1)), PI - acos(clamp((a * a + c * c - d * d) / (2 * a * c), -1, 1))];
}

function stand(S) {
  S.x = 0; S.y = 0.895;
  for (const f of S.feet) f.x = f.y = f.z = f.pitch = 0;
}
/** On the office chair, soles on the floor, whatever her height. */
function sit(S, size) {
  S.y = CHAIR / size + 0.085;
  for (const f of S.feet) f.z = 0.38;
}
/** Hand of one arm to a point before her shoulder line, the torso leaning by `lean`. */
function hand(B, S, s, forward, y, lean) {
  const [to, up, bend] = reach(UPPER, FORE, forward - 0.38 * sin(lean), S.y + 0.08 + 0.38 * cos(lean) - y);
  B['arm' + s].rotation.x = -(to - up) - lean;
  B['fore' + s].rotation.x = -bend;
}

const POSES = {
  idle(B, S, t) { // her weight goes from one leg to the other
    S.x = sin(t * 0.6) * 0.022; S.y -= abs(sin(t * 0.6)) * 0.006;
    B.torso.rotation.z = -sin(t * 0.6) * 0.035;
    B.head.rotation.y = sin(t * 0.43) * 0.5 * smooth(abs(sin(t * 0.17)));
    B.armL.rotation.z = 0.08; B.armR.rotation.z = -0.08;
  },
  think(B, S, t) { // hand to chin, rising dots
    S.x = -0.02;
    B.armR.rotation.set(-0.75, 0, 0.3); B.foreR.rotation.set(-1.95, 0, 0.35);
    B.armL.rotation.set(-0.3, 0, -0.15); B.foreL.rotation.set(-0.5, 0, -1.1);
    B.head.rotation.set(-0.12, 0.15, 0.17 + sin(t * 0.9) * 0.05);
    for (let i = 1; i <= 3; i++) B['dot' + i].scale.setScalar(max(0, sin(t * 3 - i * 0.9)) * 0.7 + 0.45);
  },
  work(B, S, t, size) { // seated, typing: bursts of keys, then a glance at the screen
    sit(S, size);
    const lean = 0.14, busy = smooth(clamp(sin(t * 0.8) * 2 + 1.3, 0, 1));
    B.torso.rotation.x = lean; B.head.rotation.x = 0.04 + busy * 0.12; B.head.rotation.y = 0.12 * (1 - busy);
    for (const [s, k] of SIDES) {
      const key = max(0, sin(t * 13 + (k > 0 ? 0 : 2.4))) * busy, along = sin(t * 2.3 + k) * 0.02 * busy;
      hand(B, S, s, KEYS.z / size, (KEYS.y + key * 0.03) / size, lean);
      B['arm' + s].rotation.z = k * 0.03; B['fore' + s].rotation.z = -k * 0.32 + along * 3;
    }
  },
  review(B, S, t, size) { // seated, chart held up, pen marking
    sit(S, size);
    B.torso.rotation.x = 0.05;
    B.head.rotation.set(0.22, 0.12 + sin(t * 1.6) * 0.14, 0);
    B.armL.rotation.set(-0.75, 0, 0); B.foreL.rotation.set(-1.45, -0.35, 0);
    B.armR.rotation.set(-0.6, 0, 0); B.foreR.rotation.set(-1.2 + sin(t * 7) * 0.08, 0.5 + sin(t * 3.5) * 0.15, 0);
    B.pad.scale.setScalar(1.25); B.pen.scale.setScalar(1);
  },
  attention(B, S, t) { // waving high, hopping: knees bend, both feet leave the floor, she lands softly
    const h = sin(t * 7), air = max(0, h) * 0.07;
    B.armR.rotation.set(0, 0, -2.6 + sin(t * 7) * 0.3); B.foreR.rotation.z = -0.35 + sin(t * 7 + 1) * 0.45;
    B.armL.rotation.z = 0.12 + max(0, h) * 0.2;
    B.head.rotation.x = -0.12;
    S.y += h > 0 ? air : h * 0.045;
    for (const f of S.feet) { f.y = air; f.pitch = max(0, h) * 0.45; }
  },
  wait(B, S, t) { // arms crossed, weight on one leg, the other foot tapping its toe
    S.x = 0.03; S.y -= 0.012;
    B.armL.rotation.set(-0.35, 0, -0.12); B.foreL.rotation.set(-0.95, 0, -1.35);
    B.armR.rotation.set(-0.45, 0, 0.12); B.foreR.rotation.set(-0.85, 0, 1.35);
    B.torso.rotation.z = -0.04;
    B.head.rotation.set(0.04, sin(t * 0.6) * 0.3, 0.05);
    S.feet[1].z = 0.12; S.feet[1].x = -0.03;
    S.feet[1].pitch = -max(0, sin(t * 7)) * 0.38 * smooth(clamp(sin(t * 0.9) * 2 + 1, 0, 1)); // three or four taps, a rest
  },
  damaged(B, S, t) { // slumped, swaying, smoke overhead
    S.y = 0.83; S.x = sin(t * 1.4) * 0.02;
    B.torso.rotation.set(0.42, 0, sin(t * 1.4) * 0.09);
    B.head.rotation.set(0.35, 0, 0.2);
    B.armL.rotation.set(-0.45, 0, 0.1); B.armR.rotation.set(-0.3, 0, -0.1);
    S.feet[0].z = 0.05; S.feet[1].z = -0.04;
    for (let i = 1; i <= 3; i++) {
      const k = (t * 0.45 + i / 3) % 1;
      const o = B['smoke' + i];
      o.scale.setScalar(sin(k * PI) * 1.2);
      o.position.y = 1.7 + k * 0.65;
    }
  },
  talk(B, S, t) { // one hand speaks, then the other; she nods at the end of a sentence
    const turn = smooth(clamp(sin(t * 1.1) * 1.5 + 0.5, 0, 1)), beat = sin(t * 4.3);
    for (const [s, k] of SIDES) {
      const on = k > 0 ? turn : 1 - turn;
      B['arm' + s].rotation.set(-0.2 - on * (0.35 + beat * 0.12), 0, k * (0.1 + on * 0.12));
      B['fore' + s].rotation.set(-0.55 - on * (0.75 + sin(t * 4.3 + 0.9) * 0.3), 0, -k * 0.25 + on * k * 0.45);
    }
    S.x = (turn - 0.5) * 0.03;
    B.torso.rotation.y = (turn - 0.5) * 0.16;
    B.head.rotation.set(max(0, sin(t * 2.2)) * sin(t * 8) * 0.09, (turn - 0.5) * -0.25, 0);
  },
};

// How she stands at rest, over the idle pose.
const STANCES = {
  behind(B) { for (const [s, k] of SIDES) { B['arm' + s].rotation.set(0.45, 0, k * 0.16); B['fore' + s].rotation.set(-0.1, 0, -k * 0.75); } },
  akimbo(B, S) { for (const [s, k] of SIDES) { B['arm' + s].rotation.set(0.15, 0, k * 0.72); B['fore' + s].rotation.set(-0.35, 0, -k * 1.5); } S.feet[0].x = 0.09; S.feet[1].x = -0.09; S.y -= 0.01; },
  hip(B, S) { B.armR.rotation.set(0.1, 0, -0.68); B.foreR.rotation.set(-0.35, 0, 1.45); S.x += 0.02; S.feet[1].x = -0.03; },
  ready(B, S) { B.torso.rotation.x = 0.14; B.head.rotation.x = -0.12; for (const [s, k] of SIDES) { B['arm' + s].rotation.set(0.3, 0, k * 0.22); B['fore' + s].rotation.x = -0.9; } S.y = 0.875; S.feet[0].z = 0.12; S.feet[1].z = -0.1; S.feet[1].pitch = 0.2; },
  clasped(B) { for (const [s, k] of SIDES) { B['arm' + s].rotation.set(-0.3, 0, -k * 0.02); B['fore' + s].rotation.set(-0.5, 0, -k * 0.85); } },
};

/** Upper body and hips of the walk; her feet belong to `createGait`. */
function walkPose(B, S, g) {
  const p = g.phase * PI * 2, run = g.run;
  for (const [s, k] of SIDES) {                 // each arm goes with the opposite leg
    B['arm' + s].rotation.set(0.05 + k * cos(p) * (0.4 + run * 0.25), 0, k * 0.09);
    B['fore' + s].rotation.x = -0.3 - run * 0.85 + k * cos(p) * 0.15;
  }
  B.torso.rotation.set(0.05 + run * 0.09, -cos(p) * 0.09, 0);
  B.head.rotation.x = -0.03 - run * 0.05;
  S.y = 0.85 - cos(p * 2 - PI * 2 * g.duty) * 0.02 * (run * 2 - 0.7); // walking she rises over the planted foot, running between two
}

/** Her steps, from the ground she truly covers (and the turns she makes): a planted foot stays where it is on the floor,
 *  the other flies to where the next step will need it. Stopping, she brings her feet home with a last step each. */
function createGait() {
  const feet = [1, -1].map(side => ({ side, x: 0, z: 0, lift: 0, pitch: 0, air: false, ready: true, q: 0, from: null }));
  const settled = f => hypot(f.x, f.z) < 0.01;
  const g = { phase: 0, sink: 0, run: 0, duty: 0.6, feet, step, home };
  let vx = 0, vz = 0, vyaw = 0, active = false;
  function home() { g.sink = 0; vx = vz = vyaw = 0; active = false; for (const f of feet) Object.assign(f, { x: 0, z: 0, lift: 0, pitch: 0, air: false, ready: true, q: 0 }); }
  /** She moved by (dx, dz) metres in her own axes, at her own scale, and turned by `yaw`, in `dt` seconds. */
  function step(dx, dz, yaw, dt) {
    const k = 1 - Math.exp(-dt * 20);
    vx += (dx / dt - vx) * k; vz += (dz / dt - vz) * k; vyaw += (yaw / dt - vyaw) * k;
    const speed = hypot(vx, vz), pace = speed + abs(vyaw) * 0.2, moving = pace > 0.15;
    g.run = clamp((speed - 1.4) / 2.1, 0, 1); g.duty = 0.62 - g.run * 0.24;
    if (!active && !moving && feet.every(settled)) return;
    if (!active) { active = true; g.phase = g.duty; } // the left foot leaves first
    const rate = moving ? max(1.6, speed * g.duty / 0.54) : 2.8;
    g.phase = (g.phase + rate * dt) % 1;
    const c = cos(yaw), n = sin(yaw);
    // What stays put on the floor while she moves by (dx, dz): a planted sole, or a spot the foot aims at or leaves from.
    const slide = (p, side) => { const x = side * 0.1 + p.x, z = p.z; p.x = x * c - z * n - side * 0.1 - dx; p.z = x * n + z * c - dz; };
    feet.forEach((f, i) => {
      const p = (g.phase + i * 0.5) % 1;
      const far = hypot(f.x, f.z), other = feet[1 - i];
      if (p < g.duty) f.ready = true;
      if (f.air && f.q >= 1) { f.air = false; f.lift = 0; }
      else if (!f.air && ((p >= g.duty && f.ready && (moving || !settled(f))) || (far > 0.36 && !other.air) || far > 0.5)) { // her turn, or left too far behind
        f.air = true; f.ready = false; f.q = 0; f.from = { x: f.x, z: f.z, pitch: f.pitch };
      }
      if (f.air) {
        const q = f.q = min(1, f.q + dt * rate / (1 - g.duty)), air = (1 - g.duty) / rate, ahead = moving ? g.duty / rate * 0.42 : 0;
        // Its path on the floor eases in and out (no speed at lift-off, none at touchdown), so it neither jerks nor skids.
        // Her hips cover vx * air * q of the way meanwhile, so the hip-local position takes that back out.
        // The last fifth of the swing it stays over its landing spot while it comes down, so it touches down still.
        const e = smooth(min(1, q / 0.8)), reach = air + ahead;
        f.x = f.from.x + (vx * reach - f.from.x) * e - vx * air * q; f.z = f.from.z + (vz * reach - f.from.z) * e - vz * air * q;
        f.lift = sin(PI * q) * (0.045 + g.run * 0.09);
        f.pitch = f.from.pitch * (1 - q) ** 2 + g.run * 0.7 * sin(PI * q) * (1 - q);
      } else {
        slide(f, f.side);
        f.pitch = clamp((-f.z - 0.06) * 1.9, 0, 0.7);  // the heel comes up behind her, the toes hold
      }
    });
    if (!moving && feet.every(f => !f.air && settled(f))) home();
  }
  return g;
}

/** Bends both legs so that the hips and the feet are where the pose and the gait want them. */
function solveLegs(B, S, g, dt) {
  // The hips sink rather than pull a planted foot off its place, and rise again without a jerk.
  let sink = 0;
  for (let i = 0; i < 2; i++) {
    const f = S.feet[i], w = g.feet[i], away = hypot(f.z + w.z, f.x + w.x - S.x);
    if (!w.air) sink = max(sink, S.y - (f.y + ANKLE + w.pitch * 0.13 + Math.sqrt(max(0.05, (THIGH + SHIN - 0.004) ** 2 - away ** 2))));
  }
  g.sink = max(sink, g.sink - 0.48 * dt); // the hips rise at half a metre a second, however fast the frames come
  S.y -= g.sink;
  B.hips.position.x = S.x; B.hips.position.y = S.y;
  SIDES.forEach(([s], i) => {
    const f = S.feet[i], w = g.feet[i], pitch = f.pitch + w.pitch, c = cos(pitch), n = sin(pitch), pivot = pitch > 0 ? TOE_Z : HEEL_Z;
    const x = f.x + w.x - S.x, z = f.z + w.z + pivot + ANKLE * n - pivot * c, y = f.y + w.lift + ANKLE * c + pivot * n;
    const [to, up, bend] = reach(THIGH, SHIN, z, hypot(S.y - y, x)), side = atan2(x, S.y - y);
    B['leg' + s].rotation.set(-(to + up), 0, side, 'ZXY');
    B['shin' + s].rotation.x = bend;
    B['foot' + s].rotation.set(pitch + to + up - bend, 0, -side, 'XZY');
  });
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
  mesh.boundingBox = new THREE.Box3(new THREE.Vector3(-0.8, 0, -0.8), new THREE.Vector3(0.8, 2.4, 0.8));
  const object3d = new THREE.Group();
  mesh.scale.set(design.height * design.bulk, design.height, design.height * design.bulk);
  object3d.add(mesh);

  const B = Object.fromEntries(bones.map(b => [b.name, b]));
  const S = { x: 0, y: 0, feet: [{}, {}] }, gait = createGait();
  let activity = 'idle', walking = false, disposed = false;
  let t = (hash(String(ship.name)) % 100) / 10; // so that they do not move in step
  // A change of pose starts from the one she shows: `past` keeps it, `k` goes from 0 to 1.
  const past = { q: bones.map(() => new THREE.Quaternion()), scale: bones.map(() => 1), S: null };
  const now_q = new THREE.Quaternion(); // scratch, for the blend, so that no frame allocates one per bone
  let k = 1, place = null, unmoved = 0, footing = null;

  function pose(t, dt = 0) {
    bones.forEach((b, i) => { b.position.copy(rest[i]); b.rotation.set(0, 0, 0); b.scale.setScalar(1); });
    for (const n of PROPS) B[n].scale.setScalar(0);
    B.torso.scale.setScalar(1 + sin(t * 1.8) * 0.008); // breathing
    stand(S);
    if (walking) walkPose(B, S, gait);
    else { POSES[activity](B, S, t, design.height); if (activity === 'idle') STANCES[design.stance]?.(B, S); }
    if (k < 1) {
      const e = smooth(k), mix = (a, b) => a + (b - a) * e;
      bones.forEach((b, i) => { now_q.copy(b.quaternion); b.quaternion.slerpQuaternions(past.q[i], now_q, e); b.scale.setScalar(mix(past.scale[i], b.scale.x)); });
      S.x = mix(past.S.x, S.x); S.y = mix(past.S.y, S.y);
      S.feet.forEach((f, i) => { for (const n of ['y', 'pitch']) f[n] = mix(past.S.feet[i][n], f[n]); });
    }
    // Another footing (she sits, spreads her legs): each foot stays where it is until it steps to its new place.
    if (footing) S.feet.forEach((f, i) => { gait.feet[i].x += footing[i].x - f.x; gait.feet[i].z += footing[i].z - f.z; });
    footing = S.feet.map(f => ({ x: f.x, z: f.z }));
    solveLegs(B, S, gait, dt);
  }
  function change(next) {
    const before = walking ? 'walk' : activity;
    next();
    if (disposed || before === (walking ? 'walk' : activity)) return;
    bones.forEach((b, i) => { past.q[i].copy(b.quaternion); past.scale[i] = b.scale.x; });
    past.S = structuredClone(S);
    k = 0;
  }
  /** Where she went since the last frame, in her own axes: the scene moves her, her feet follow. */
  function follow(dt) {
    object3d.updateWorldMatrix(true, false);
    const e = object3d.matrixWorld.elements, now = { x: e[12], z: e[14], yaw: atan2(e[8], e[10]) }, was = place || now;
    place = now;
    const dx = now.x - was.x, dz = now.z - was.z, c = cos(now.yaw), n = sin(now.yaw), size = design.height * design.bulk;
    const turn = atan2(sin(now.yaw - was.yaw), cos(now.yaw - was.yaw)); // through the door she turns about pi: a jump, not a turn
    if (hypot(dx, dz) > dt * 8 + 0.02 || abs(turn) > dt * 35) { footing = null; return gait.home(); } // put elsewhere, not walked there
    unmoved = walking && hypot(dx, dz) < 1e-5 ? unmoved + dt : 0;
    if (unmoved > 0.15) return gait.step(0, 1.4 * dt, 0, dt); // walking on the spot (the test page)
    gait.step((dx * c - dz * n) / size, (dx * n + dz * c) / size, turn, dt);
  }
  pose(t);

  return {
    object3d,
    setActivity(name) { change(() => { activity = Object.hasOwn(POSES, name) ? name : 'idle'; }); },
    setWalking(on) { change(() => { walking = !!on; }); },
    /** `dt` 0 is reduced motion: the pose at once, at rest, without a transition. */
    update(dt) {
      if (disposed) return;
      if (!(dt > 0)) { k = 1; place = footing = null; gait.home(); pose(0); return; }
      t += dt; k = min(1, k + dt / 0.32);
      follow(dt);
      pose(t, dt);
    },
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
