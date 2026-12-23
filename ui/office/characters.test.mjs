// node --test ui/office/
// The feet of a walking ship, seen from outside: the scene moves `object3d`, `update(dt)` follows.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

// The page resolves 'three' with an import map; Node needs the same two rules.
register('data:text/javascript,' + encodeURIComponent(`
  const vendor = ${JSON.stringify(new URL('./vendor/', import.meta.url).href)};
  export function resolve(name, context, next) {
    if (name === 'three') return next(vendor + 'three.module.js', context);
    if (name.startsWith('three/addons/')) return next(vendor + 'addons/' + name.slice(13), context);
    return next(name, context);
  }
`));
const THREE = await import('three');
const { createCharacter } = await import('./characters.js');

async function ship() {
  const c = await createCharacter({ id: 1, name: 'Atago', role: 'escort-lead', color: '#888888' });
  let mesh;
  c.object3d.traverse(o => { if (o.isSkinnedMesh) mesh = o; });
  const feet = ['footL', 'footR'].map(n => mesh.skeleton.bones.find(b => b.name === n));
  const step = dt => { c.update(dt); c.object3d.updateMatrixWorld(true); };
  return { c, feet, step };
}

/** Both ankles side by side under her, as when she stands: the feet were reset. */
function assertHome({ c, feet }) {
  for (const b of feet) {
    const z = c.object3d.worldToLocal(b.getWorldPosition(new THREE.Vector3())).z;
    assert.ok(Math.abs(z) < 1e-3, `a foot is ${z.toFixed(3)} m ahead of her or behind`);
  }
}

/** She walks straight ahead until one foot is well before the other. */
function stride(s) {
  s.c.setWalking(true);
  for (let i = 0; i < 90; i++) {
    s.c.object3d.position.z += 3 / 60; s.step(1 / 60);
    const [l, r] = s.feet.map(b => b.getWorldPosition(new THREE.Vector3()).z);
    if (i > 30 && Math.abs(l - r) > 0.3) return;
  }
  assert.fail('the test needs her in mid stride');
}

test('planted feet stay put through a corner', async () => {
  const s = await ship(), { object3d } = s.c, dt = 1 / 60, speed = 3;
  // A foot flat on the floor (toe and heel down) keeps its ankle where it is. The ankle, because the sole still
  // turns about it with her: a foot has no heading of its own.
  const feet = s.feet.map(b => ({ b, was: null }));
  const path = [[0, 2], [2.2, 2]];
  let yaw = 0, goal = 0, drift = 0, contacts = 0;
  s.c.setWalking(true);
  while (path.length) { // as the scene walks her: straight legs, her heading easing round the corner
    const [tx, tz] = path[0], p = object3d.position, d = Math.hypot(tx - p.x, tz - p.z), way = Math.min(d, speed * dt);
    if (d > 1e-4) goal = Math.atan2(tx - p.x, tz - p.z);
    p.x += d ? (tx - p.x) * way / d : 0; p.z += d ? (tz - p.z) * way / d : 0;
    if (d <= speed * dt) path.shift();
    yaw += Math.atan2(Math.sin(goal - yaw), Math.cos(goal - yaw)) * (1 - Math.exp(-dt * 10));
    object3d.rotation.y = yaw;
    s.step(dt);
    const turning = Math.abs(goal - yaw) > 0.01;
    for (const o of feet) {
      const flat = [0.165, -0.085].every(z => o.b.localToWorld(new THREE.Vector3(0, -0.08, z)).y < 0.004);
      const now = flat ? o.b.getWorldPosition(new THREE.Vector3()) : null;
      if (turning && now && o.was) { drift += Math.hypot(now.x - o.was.x, now.z - o.was.z); contacts++; }
      o.was = now;
    }
  }
  assert.ok(contacts > 10, `only ${contacts} contacts seen in the corner`);
  assert.ok(drift / contacts < 0.002, `a planted ankle moves ${(drift / contacts * 1000).toFixed(1)} mm a frame`);
});

test('a half turn resets the feet at the 0.1 s frame cap', async () => {
  const s = await ship();
  stride(s);
  s.c.object3d.rotation.y = Math.PI;
  s.step(0.1); // the longest step the scene gives
  assertHome(s);
});

test('a jump through the door resets the feet', async () => {
  const s = await ship();
  stride(s);
  s.c.object3d.rotation.y = Math.PI; // the door faces the other way, and may be close by: only the turn gives it away
  s.step(1 / 60);
  assertHome(s);
});
