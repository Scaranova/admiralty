// The scene engine: isometric camera, ships on the move, picking, name tags and bubbles. API: CONTRACT.md.
// It shows what it is told and decides nothing. Texts live in an overlay of real elements (textContent only),
// so they stay sharp at any zoom and reachable with the keyboard.
import * as THREE from 'three';
import { buildLayout } from './layout.js';
import { createGrid, createSeating, yawTo } from './nav.js';
import { createRooms } from './rooms.js';

const ELEVATION = Math.atan(Math.SQRT1_2);                    // true isometric
const SIN = Math.sin(ELEVATION), COS = Math.cos(ELEVATION), QUARTER = Math.PI / 2;
const SEATED = new Set(['work', 'review']);                   // poses made for a chair
const BUSY = new Set(['work', 'think', 'review']);            // her desk is lit
const SPEED = { destroyer: 3.5, escort: 3, 'escort-lead': 3, carrier: 2.7, battleship: 2.5, flagship: 2.6 };
const OP_COLORS = ['#b3443a', '#2f6da3', '#3f8560', '#c08a2c', '#7a5aa0', '#2d8c93', '#a8567c', '#64748b'];
const TALL = 1.75;                                            // top of a head, for tags and picking
const { min, max, hypot, abs, round } = Math;
const clamp = (x, a, b) => min(b, max(a, x));
const turn = (from, to) => { const d = (to - from) % (2 * Math.PI); return d > Math.PI ? d - 2 * Math.PI : d < -Math.PI ? d + 2 * Math.PI : d; };
const safeColor = c => (/^#[0-9a-f]{6}$/i.test(c || '') ? c : '#5b7a99');

const CSS = `
.office-labels{position:fixed;overflow:hidden;pointer-events:none;contain:strict;font:600 12px/1.25 system-ui,sans-serif}
.office-labels>*{position:absolute;left:0;top:0;margin:0;white-space:nowrap;will-change:transform;transition:opacity .15s}
.office-labels button{all:unset;position:absolute;box-sizing:border-box;cursor:pointer;text-align:center}
.office-labels .ship{padding:1px 7px;border-radius:9px;background:#fffdf5e8;color:#1c3149;border-left:4px solid var(--c)}
.office-labels .ship.alert{background:#ffd34d;color:#3a2500;border-color:#b3362a;font-size:13px;box-shadow:0 0 0 2px #b3362a}
.office-labels .op{padding:3px 9px;max-width:136px;white-space:normal;overflow-wrap:anywhere;border-radius:4px;background:#1f3a5ff0;color:#fff;border:1px solid #c9a24a;border-bottom:4px solid var(--c)}
.office-labels .board{padding:1px 8px;border-radius:4px;background:#fffdf5e8;color:#1c3149}
.office-labels .hot{outline:2px solid #c9a24a}
.office-labels .faint{opacity:0}
.office-labels button:focus-visible{opacity:1;outline:3px solid #b8902a;outline-offset:2px;z-index:3}
.office-labels .bubble{max-width:230px;white-space:normal;overflow-wrap:anywhere;padding:6px 10px;border-radius:11px;background:#fffdf5;color:#1c3149;font-weight:500;box-shadow:0 2px 8px #0f1f3340;z-index:2}
.office-labels .bubble::after{content:"";position:absolute;left:50%;bottom:-6px;margin-left:-6px;border:6px solid transparent;border-bottom:0;border-top-color:#fffdf5}
.office-labels.still>*{transition:none}`;

/** Stands in while no character is available: a plain figure in the ship's colour. */
function placeholder(ship) {
  const object3d = new THREE.Group(), geo = [new THREE.CapsuleGeometry(0.22, 0.85, 3, 8), new THREE.IcosahedronGeometry(0.19, 1)];
  const mats = [new THREE.MeshLambertMaterial({ color: safeColor(ship.color) }), new THREE.MeshLambertMaterial({ color: '#f0cfae' })];
  geo.forEach((g, i) => { const m = new THREE.Mesh(g, mats[i]); m.position.y = i ? 1.55 : 0.68; object3d.add(m); });
  return { object3d, setActivity() {}, setWalking() {}, update() {}, dispose() { for (const x of [...geo, ...mats]) x.dispose(); object3d.removeFromParent(); } };
}

/** Height of what a character shows, feet at 0; null if that cannot be told. Props scaled to nothing do not count. */
function heightOf(object3d) {
  let top = 0;
  const v = [new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3()], ab = new THREE.Vector3(), ac = new THREE.Vector3();
  object3d.updateMatrixWorld(true);
  object3d.traverseVisible(o => {
    if (!o.isMesh) return;
    const index = o.geometry.index, n = index ? index.count : o.geometry.attributes.position.count;
    for (let i = 0; i + 2 < n; i += 3) {
      v.forEach((p, k) => o.getVertexPosition(index ? index.getX(i + k) : i + k, p).applyMatrix4(o.matrixWorld));
      if (ab.subVectors(v[1], v[0]).cross(ac.subVectors(v[2], v[0])).lengthSq() > 1e-14) top = Math.max(top, v[0].y, v[1].y, v[2].y);
    }
  });
  return top > 0.5 && top < 4 ? top : null;
}

export function createScene(canvas, { characters, reducedMotion = false } = {}) {
  const make = characters?.createCharacter || (typeof characters === 'function' ? characters : async s => placeholder(s));
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, powerPreference: 'high-performance' });
  const coarse = matchMedia('(pointer: coarse)').matches;
  // Detail steps down when frames come too slowly: moving shadows go first, then resolution.
  const PIXELS = 2.6e6, quality = { shadows: !coarse, scale: 1, ratio: 1 };
  renderer.shadowMap.enabled = true; renderer.shadowMap.type = THREE.PCFShadowMap; renderer.shadowMap.autoUpdate = false;

  const scene = new THREE.Scene(), camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0.1, 320);
  let layout = buildLayout(0), grid = createGrid(layout), rooms = createRooms(layout), disposed = false;
  const seating = createSeating(layout, grid);
  scene.add(rooms.group); scene.background = rooms.sky;

  const ships = new Map(), listeners = { pick: new Set(), hover: new Set() };
  let ops = [], tasks = [], still = !!reducedMotion, nightK = 0, nightGoal = 0, clock = 0, shadowsStale = true, dirty = true;
  const started = performance.now();
  const emit = (kind, x) => { for (const fn of [...listeners[kind]]) try { fn(x); } catch (err) { console.error(err); } };
  const invalidate = () => { dirty = true; };

  // ---------- shared bits under and over the ships ----------
  const MAX = 64;
  const blobGeo = (() => {                                    // soft contact shadow: dark centre, clear rim
    const g = new THREE.CircleGeometry(0.42, 20).rotateX(-QUARTER), n = g.attributes.position.count, c = new Float32Array(n * 4);
    c[3] = 0.42;
    g.setAttribute('color', new THREE.BufferAttribute(c, 4));
    return g;
  })();
  const blobMat = new THREE.MeshBasicMaterial({ vertexColors: true, transparent: true, depthWrite: false });
  const blobs = new THREE.InstancedMesh(blobGeo, blobMat, MAX);
  blobs.frustumCulled = false; blobs.count = 0;
  const gold = new THREE.MeshBasicMaterial({ color: '#ffc21f' }), ink = new THREE.MeshBasicMaterial({ color: '#7a1f16', side: THREE.BackSide });
  const markGeo = [new THREE.CylinderGeometry(0.13, 0.06, 0.42, 8).translate(0, 0.36, 0), new THREE.IcosahedronGeometry(0.09, 1)];
  const ringGeo = new THREE.TorusGeometry(0.55, 0.035, 6, 32).rotateX(QUARTER);
  const hoverRing = new THREE.Mesh(ringGeo, new THREE.MeshBasicMaterial({ color: '#ffe08a' }));
  hoverRing.visible = false;
  scene.add(blobs, hoverRing);
  function createMarker() {
    const g = new THREE.Group(), sign = new THREE.Group(), ring = new THREE.Mesh(ringGeo, gold);
    for (const m of markGeo) { const back = new THREE.Mesh(m, ink); back.scale.setScalar(1.18); sign.add(new THREE.Mesh(m, gold), back); }
    ring.position.y = 0.05; g.add(sign, ring); g.userData = { sign, ring };
    return g;
  }

  // ---------- overlay ----------
  const style = document.createElement('style');
  style.textContent = CSS;
  const overlay = document.createElement('div');
  overlay.className = 'office-labels';
  document.head.append(style); canvas.after(overlay);
  overlay.classList.toggle('still', still);
  const labels = new Set();
  function createLabel(cls, hit, anchor) {
    const el = document.createElement('button');
    el.type = 'button'; el.className = cls;
    const l = { el, hit, anchor, w: 0, h: 0, x: 0, y: 0, on: false, shown: '', cls };
    el.addEventListener('click', ev => { ev.stopPropagation(); emit('pick', { ...l.hit }); });
    el.addEventListener('focus', () => { if (el.matches(':focus-visible') && l.hit.type !== 'board') focus({ [l.hit.type]: l.hit.id }); invalidate(); });
    overlay.append(el); labels.add(l);
    return l;
  }
  const setText = (l, text) => { if (l.el.textContent !== text) { l.el.textContent = text; l.w = 0; invalidate(); } };
  const dropLabel = l => { l.el.remove(); labels.delete(l); };
  const boardAt = layout.furniture.find(f => f.type === 'board');
  const boardLabel = createLabel('board', { type: 'board' }, () => ({ x: boardAt.x, y: 3.5, z: boardAt.z }));
  setText(boardLabel, 'Order board');

  // ---------- camera: `view` is what is shown, `goal` where it glides ----------
  let W = 1, H = 1, insets = { left: 0, right: 0, top: 0, bottom: 0 }, follow = null, touched = false;
  const view = { x: 0, z: 0, az: Math.PI / 4, ppm: 30 }, goal = { ...view };
  const centreX = () => insets.left + (W - insets.left - insets.right) / 2, centreY = () => insets.top + (H - insets.top - insets.bottom) / 2;
  const right = (az = view.az) => ({ x: Math.cos(az), z: -Math.sin(az) }), near = (az = view.az) => ({ x: Math.sin(az), z: Math.cos(az) });
  const fit = () => {                                         // pixels per metre at which the whole building shows
    const { bounds: b } = layout, side = (b.x1 - b.x0 + b.z1 - b.z0) * Math.SQRT1_2;
    return min((W - insets.left - insets.right) / side, (H - insets.top - insets.bottom) / (side * SIN + 4));
  };
  const limits = () => [max(4, fit() * 0.75), max(fit() * 1.5, 170)];
  function home() {
    const tight = W / H < 0.9, { bounds: b } = layout;
    // On a phone the whole building would be too small to read: open on the desks and the front rug.
    Object.assign(goal, tight ? { x: -4.2, z: 2.6, ppm: max(fit() * 1.9, min(W / 17, H / 34)) } : { x: b.x - 0.9, z: b.z - 0.9, ppm: fit() });
    goal.az = view.az + turn(view.az, Math.PI / 4);
    follow = null; invalidate();
  }
  function settle() {
    const { bounds: b } = layout, [lo, hi] = limits();
    goal.x = clamp(goal.x, b.x0 - 3, b.x1 + 3); goal.z = clamp(goal.z, b.z0 - 3, b.z1 + 3); goal.ppm = clamp(goal.ppm, lo, hi);
  }
  function project(p) {
    const r = right(), n = near(), dx = p.x - view.x, dz = p.z - view.z;
    return { x: centreX() + (dx * r.x + dz * r.z) * view.ppm, y: centreY() + ((dx * n.x + dz * n.z) * SIN - (p.y || 0) * COS) * view.ppm };
  }
  /** The point of the plane at height y under a pixel. */
  function unproject(px, py, y = 0, v = view) {
    const r = right(v.az), n = near(v.az), a = (px - centreX()) / v.ppm, b = ((py - centreY()) / v.ppm + y * COS) / SIN;
    return { x: v.x + r.x * a + n.x * b, z: v.z + r.z * a + n.z * b };
  }
  function zoomAt(factor, px, py) {
    const held = unproject(px, py, 0, goal), [lo, hi] = limits();
    goal.ppm = clamp(goal.ppm * factor, lo, hi);
    const now = unproject(px, py, 0, goal);
    if (follow == null) { goal.x += held.x - now.x; goal.z += held.z - now.z; }
    settle(); touched = true; invalidate();
  }
  function dragBy(dx, dy) {                                   // the floor stays under the finger
    const r = right(), n = near(), a = -dx / view.ppm, b = -dy / view.ppm / SIN;
    goal.x += r.x * a + n.x * b; goal.z += r.z * a + n.z * b;
    follow = null; touched = true; settle(); view.x = goal.x; view.z = goal.z; invalidate();
  }
  function moveCamera(dt) {
    const s = ships.get(follow);
    if (s?.visible) { goal.x = s.pos.x; goal.z = s.pos.z; settle(); }
    const k = still ? 1 : 1 - Math.exp(-dt * 9), before = { ...view };
    for (const key of ['x', 'z', 'az', 'ppm']) {
      view[key] += (goal[key] - view[key]) * k;
      if (abs(goal[key] - view[key]) < 1e-3) view[key] = goal[key];
    }
    const n = near(), D = 120;
    camera.position.set(view.x + n.x * COS * D, SIN * D, view.z + n.z * COS * D);
    camera.lookAt(view.x, 0, view.z);
    const cx = centreX(), cy = centreY();
    camera.left = -cx / view.ppm; camera.right = (W - cx) / view.ppm; camera.top = cy / view.ppm; camera.bottom = -(H - cy) / view.ppm;
    camera.updateProjectionMatrix();
    rooms.cutAway(n.x, n.z);
    return before.x !== view.x || before.z !== view.z || before.az !== view.az || before.ppm !== view.ppm;
  }
  function resize() {
    const box = canvas.getBoundingClientRect();
    if (!box.width || !box.height) return;
    W = box.width; H = box.height;
    const full = min(devicePixelRatio || 1, 2, max(1, Math.sqrt(PIXELS / (W * H))));
    quality.ratio = max(min(1, full), full * quality.scale);   // never softer than one pixel per CSS pixel
    renderer.setPixelRatio(quality.ratio); renderer.setSize(W, H, false);
    Object.assign(overlay.style, { left: `${box.left}px`, top: `${box.top}px`, width: `${W}px`, height: `${H}px` });
    if (!touched && follow == null) { home(); Object.assign(view, goal); } else settle();
    invalidate();
  }

  // ---------- ships ----------
  function setShips(list) {
    const ids = list.map(s => s.id);
    for (const [id, s] of ships) if (!ids.includes(id)) { removeShip(s); ships.delete(id); }
    seating.setShips(ids);
    for (const ship of list) {
      const old = ships.get(ship.id);
      if (old) { old.ship = ship; dress(old); continue; }
      const s = {
        id: ship.id, ship, holder: new THREE.Group(), char: null, pos: { ...layout.door }, yaw: layout.door.yaw, spot: null, path: [], sit: 0, chair: null,
        activity: 'idle', visible: false, leaving: false, walking: false, marker: null, bubble: null, done: null, gone: false,
        fresh: true,                                          // not placed yet, see justLoaded
        tall: TALL,                                           // measured once her character is there
      };
      s.holder.visible = false;
      s.label = createLabel('ship', { type: 'ship', id: ship.id }, () => ({ x: s.holder.position.x, y: s.tall + 0.08 - s.sit * 0.35 + (s.marker ? 1.2 : 0), z: s.holder.position.z }));
      ships.set(ship.id, s); scene.add(s.holder); dress(s);
      Promise.resolve().then(() => make(ship)).catch(err => { console.warn(`no character for ${ship.name}:`, err); return placeholder(ship); }).then(c => {
        if (s.gone || disposed) return c.dispose();
        s.tall = heightOf(c.object3d) ?? TALL;                // as she is made: standing, before any activity
        s.char = c; s.holder.add(c.object3d);
        c.object3d.traverse(o => { if (o.isMesh) o.castShadow = true; });
        c.setActivity(s.activity); c.setWalking(s.walking); c.update(0);
        shadowsStale = true; invalidate();
      });
    }
    const names = JSON.stringify(list.map(s => [s.name, s.color]));
    if (names !== painted) { painted = names; rooms.drawBoard(tasks, colorOf); }
    paintDesks();
  }
  let painted = '';                                           // the names and colours the order board shows
  function dress(s) {
    s.label.el.style.setProperty('--c', safeColor(s.ship.color)); setText(s.label, s.ship.name);
    rooms.setDesk(seating.desk(s.id), { color: safeColor(s.ship.color) });
  }
  function removeShip(s) {
    s.gone = true; finish(s); clearBubble(s); dropLabel(s.label); s.char?.dispose(); s.holder.removeFromParent();
    shadowsStale = true; invalidate();
  }
  const colorOf = name => safeColor([...ships.values()].find(s => s.ship.name === name)?.ship.color);
  const finish = s => { const f = s.done; s.done = null; f?.(); };
  // Nobody watches: the page is hidden, or the caller has covered the scene (setPaused).
  let paused = false;
  const asleep = () => document.hidden || paused;
  const instantly = () => still || asleep();
  const atDesk = s => s.visible && !s.walking && s.spot?.group === 'desk';
  function paintDesks() {
    const lit = new Set([...ships.values()].filter(s => atDesk(s) && BUSY.has(s.activity)).map(s => seating.desk(s.id)));
    const color = new Map([...ships.values()].map(s => [seating.desk(s.id), safeColor(s.ship.color)]));
    for (let i = 0; i < layout.seats.desk.length; i++) rooms.setDesk(i, { lit: lit.has(i), color: color.get(i) || null });
    invalidate();
  }
  // At page load she is simply there; later she comes in by the door.
  const justLoaded = s => s.fresh && performance.now() - started < 8000;
  const wantsSeat = s => !!s.spot?.sit && !s.walking && SEATED.has(s.activity);
  const facing = s => (s.spot?.group === 'front' ? view.az : wantsSeat(s) ? s.spot.sit.yaw : s.spot?.yaw ?? s.yaw);

  function arrive(s) {
    s.path = [];
    if (s.walking) { s.walking = false; s.char?.setWalking(false); }
    if (s.leaving) { s.leaving = false; s.visible = false; shadowsStale = true; clearBubble(s); }
    else if (s.spot) s.pos = { x: s.spot.x, z: s.spot.z };
    paintDesks(); finish(s); invalidate();
  }
  function takeSeat(s) { s.yaw = facing(s); s.sit = wantsSeat(s) ? 1 : 0; s.chair = s.spot?.sit ?? null; }
  function walk(s, to) {
    if (instantly() || !s.visible) { s.pos = { x: to.x, z: to.z }; arrive(s); takeSeat(s); return; }
    s.path = grid.path(s.pos, to);
    if (!s.path.length) return arrive(s);
    if (!s.walking) { s.walking = true; s.char?.setWalking(true); paintDesks(); }
    invalidate();
  }
  function moveTo(id, place) {
    const s = ships.get(id);
    if (!s || !place) return Promise.resolve();
    const host = place.ship != null ? ships.get(place.ship) : null;
    // Beside a ship on the move means beside where she is going; if she is away, by her desk.
    const by = place.ship == null ? null : host?.visible && host.spot ? host.spot : layout.seats.desk[seating.desk(place.ship)] || layout.rooms.desk;
    const spot = seating.claim(id, place, by);
    if (!spot) return Promise.resolve();
    finish(s);                                                // whoever awaited her former destination
    s.leaving = false;
    const there = s.visible && !s.walking && ['key', 'x', 'z', 'yaw'].every(k => s.spot?.[k] === spot[k]);
    s.spot = spot;
    s.stroll = !!place.stroll;
    if (there) return Promise.resolve();
    return new Promise(resolve => {
      s.done = resolve;
      if (justLoaded(s) && s.visible) { s.fresh = false; s.pos = { x: spot.x, z: spot.z }; arrive(s); takeSeat(s); }
      else walk(s, spot);
    });
  }
  function setVisible(id, on) {
    const s = ships.get(id);
    if (!s) return;
    if (on) {
      if (s.visible && !s.leaving) return;
      if (!s.visible) {
        s.visible = true; s.pos = { x: layout.door.x, z: layout.door.z }; s.yaw = layout.door.yaw; s.sit = 0;
        // Already sent somewhere while away: she is there at page load, else she walks there from the door.
        if (s.spot) {
          if (justLoaded(s)) { s.fresh = false; s.pos = { x: s.spot.x, z: s.spot.z }; arrive(s); takeSeat(s); }
          else walk(s, s.spot);
        }
      }
      if (s.leaving) { s.leaving = false; arrive(s); }
    } else {
      if (!s.visible || s.leaving) return;
      finish(s); seating.release(id); s.spot = null; s.leaving = true;
      setMarker(id, null);
      if (justLoaded(s)) arrive(s); else walk(s, layout.door);
    }
    paintDesks(); invalidate();
  }
  function setActivity(id, name) {
    const s = ships.get(id);
    if (!s || s.activity === name) return;
    s.activity = name; s.char?.setActivity(name);
    s.label.el.setAttribute('aria-label', `${s.ship.name}: ${name}`);
    paintDesks();
  }
  function setMarker(id, kind) {
    const s = ships.get(id);
    if (!s || !!s.marker === !!kind) return;
    if (kind) { s.marker = createMarker(); s.holder.add(s.marker); } else { s.marker.removeFromParent(); s.marker = null; }
    s.label.el.classList.toggle('alert', !!kind); s.label.w = 0; invalidate();
  }
  function clearBubble(s) { if (s.bubble) { clearTimeout(s.bubble.timer); s.bubble.el.remove(); s.bubble = null; invalidate(); } }
  function bubble(id, text, ms = 4000) {
    const s = ships.get(id);
    if (!s?.visible) return;
    clearBubble(s);
    const words = String(text ?? '').replace(/\s+/g, ' ').trim();
    if (!words) return;
    const el = document.createElement('div');
    el.className = 'bubble'; el.textContent = words.length > 120 ? `${words.slice(0, 119)}…` : words;
    overlay.append(el);
    s.bubble = { el, w: el.offsetWidth, h: el.offsetHeight, shown: '', timer: setTimeout(() => clearBubble(s), ms) };
    invalidate();
  }
  function stepShip(s, dt) {
    const h = s.holder;
    h.visible = s.visible;
    if (!s.visible) return false;
    let moved = s.walking;
    if (s.walking) {
      let left = (SPEED[s.ship.role] || 2.8) * dt;
      while (left > 0 && s.path.length) {
        const to = s.path[0], d = hypot(to.x - s.pos.x, to.z - s.pos.z);
        if (d > 1e-4) s.heading = yawTo(s.pos, to);
        if (d <= left) { s.pos = { ...to }; s.path.shift(); left -= d; }
        else { s.pos = { x: s.pos.x + (to.x - s.pos.x) * left / d, z: s.pos.z + (to.z - s.pos.z) * left / d }; left = 0; }
      }
      if (!s.path.length) { arrive(s); h.visible = s.visible; if (!s.visible) return true; }
    }
    // She gets up from the chair she is leaving before the next one counts.
    const next = s.spot?.sit;
    if (next && s.sit === 0) s.chair = next;
    const chair = s.chair, same = !!next && !!chair && next.x === chair.x && next.z === chair.z;
    const sit = wantsSeat(s) && same ? 1 : 0, yaw = s.walking ? s.heading ?? s.yaw : facing(s), k = still ? 1 : 1 - Math.exp(-dt * 10);
    if (abs(sit - s.sit) > 0.002) { s.sit += (sit - s.sit) * k; moved = true; } else s.sit = sit;
    if (abs(turn(s.yaw, yaw)) > 0.002) { s.yaw += turn(s.yaw, yaw) * k; moved = true; }
    h.position.set(chair ? s.pos.x + (chair.x - s.pos.x) * s.sit : s.pos.x, 0, chair ? s.pos.z + (chair.z - s.pos.z) * s.sit : s.pos.z);
    h.rotation.y = s.yaw;
    if (s.marker) {
      const { sign, ring } = s.marker.userData, t = still ? 0 : clock;
      sign.position.y = s.tall + 0.35 + abs(Math.sin(t * 3)) * 0.16; sign.rotation.y = view.az - s.yaw;
      ring.scale.setScalar(1 + (still ? 0.2 : (t * 0.7 % 1) * 0.7));
    }
    return moved;
  }

  // ---------- operations, tables, board ----------
  const active = list => list.filter(o => (!o.kind || o.kind === 'op') && o.status !== 'done');
  function setOperations(list) {
    ops = active(list);
    const ids = ops.map(o => o.id);
    if (!seating.setOperations(ids)) { rebuild(ids.length); seating.setOperations(ids); }
    for (const l of [...labels]) if (l.hit.type === 'op' && !ids.includes(l.hit.id)) dropLabel(l);
    const have = new Map([...labels].filter(l => l.hit.type === 'op').map(l => [l.hit.id, l]));
    for (const o of ops) {
      const l = have.get(o.id) || createLabel('op', { type: 'op', id: o.id }, () => ({ ...table(o.id), y: 2 }));
      l.el.style.setProperty('--c', opColor(o.id));
      const name = String(o.name || `Operation ${o.id}`);
      setText(l, name.length > 42 ? `${name.slice(0, 41)}…` : name); l.el.title = name;
    }
    dressTables(); invalidate();
  }
  const opColor = id => OP_COLORS[abs(Number(id) || 0) % OP_COLORS.length];
  const table = id => { const t = layout.tables[seating.slot(id)]; return { x: t.x, z: t.z }; };
  let cloths = '';
  function dressTables() {
    const list = ops.map(o => ({ slot: seating.slot(o.id), color: opColor(o.id) })), key = list.map(t => `${t.slot}:${t.color}`).join();
    if (key !== cloths) { cloths = key; rooms.setTables(list); }
  }
  /** More operations than tables: the hall grows eastward, everything else stays in place. */
  function rebuild(slots) {
    rooms.dispose(); cloths = '';
    layout = buildLayout(slots); grid = createGrid(layout); rooms = createRooms(layout);
    seating.setLayout(layout, grid);
    scene.add(rooms.group); scene.background = rooms.sky;
    rooms.setNight(nightK); rooms.drawBoard(tasks, colorOf); paintDesks();
    for (const s of ships.values()) if (s.walking) s.path = grid.path(s.pos, s.leaving ? layout.door : s.spot);
    shadowsStale = true;
    if (!touched && follow == null) home();
  }
  let drawn = '';
  function setBoard(list) {
    const key = JSON.stringify(list.map(t => [t.id, t.summary || t.title, t.assignee, t.status]));
    if (key === drawn) return;
    drawn = key; tasks = list.slice(); rooms.drawBoard(tasks, colorOf); invalidate();
  }

  // ---------- picking, on screen: the projection is linear, no ray needed ----------
  function hitAt(px, py, slack = coarse ? 12 : 4) {
    const inBox = l => l.on && !l.el.classList.contains('faint') && px >= l.x - slack / 2 && px <= l.x + l.w + slack / 2 && py >= l.y - slack / 2 && py <= l.y + l.h + slack / 2;
    const tags = [...labels].filter(inBox).sort((a, b) => (a.hit.type === 'ship' ? 0 : 1) - (b.hit.type === 'ship' ? 0 : 1));
    if (tags.length) return tags[0].hit;
    let best = null, bestDepth = -Infinity;
    for (const s of ships.values()) if (s.visible) {
      const at = s.holder.position, a = project({ x: at.x, y: 0.15, z: at.z }), b = project({ x: at.x, y: s.tall - s.sit * 0.4, z: at.z });
      const k = clamp((py - a.y) / (b.y - a.y || 1), 0, 1), d = hypot(px - a.x - (b.x - a.x) * k, py - a.y - (b.y - a.y) * k);
      const n = near(), depth = at.x * n.x + at.z * n.z;
      if (d <= 0.3 * view.ppm + slack && depth > bestDepth) { best = s; bestDepth = depth; }
    }
    if (best) return { type: 'ship', id: best.id };
    const board = [[-2.9, 0.6], [2.9, 0.6], [2.9, 3.05], [-2.9, 3.05]].map(([dx, y]) => project({ x: boardAt.x + dx, y, z: boardAt.z }));
    const side = board.map((a, i) => { const b = board[(i + 1) % 4]; return Math.sign((b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x)); });
    if (side.every(x => x >= 0) || side.every(x => x <= 0)) return { type: 'board' };
    const top = unproject(px, py, 0.75);
    for (const o of ops) { const t = table(o.id); if (hypot(top.x - t.x, top.z - t.z) < 1.35) return { type: 'op', id: o.id }; }
    return { type: 'floor' };
  }
  let hovered = null, pointer = null;
  function updateHover() {
    const hit = pointer && !drag ? hitAt(pointer.x, pointer.y) : null;
    if (hit?.type === hovered?.type && hit?.id === hovered?.id) return;
    hovered = hit; emit('hover', hit && { ...hit }); invalidate();
  }

  // ---------- pointer, wheel, keyboard ----------
  const fingers = new Map();
  let drag = null, pinch = null;
  const at = ev => { const box = canvas.getBoundingClientRect(); return { x: ev.clientX - box.left, y: ev.clientY - box.top }; };
  const pinchOf = () => { const [a, b] = [...fingers.values()]; return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, d: hypot(a.x - b.x, a.y - b.y), a: Math.atan2(b.y - a.y, b.x - a.x) }; };
  const on = (el, type, fn, opt) => { el.addEventListener(type, fn, opt); undo.push(() => el.removeEventListener(type, fn, opt)); };
  const undo = [];
  on(canvas, 'pointerdown', ev => {
    canvas.focus({ preventScroll: true });
    try { canvas.setPointerCapture(ev.pointerId); } catch { /* a synthetic event */ }
    fingers.set(ev.pointerId, at(ev));
    if (fingers.size === 1) drag = { from: at(ev), rotate: ev.button === 2 || ev.button === 1 || ev.shiftKey, primary: ev.button === 0, far: false };
    else if (fingers.size === 2) { pinch = { ...pinchOf(), twist: 0 }; if (drag) drag.far = true; }
  });
  on(canvas, 'pointermove', ev => {
    const p = at(ev), old = fingers.get(ev.pointerId);
    pointer = ev.pointerType === 'touch' ? null : p;
    if (!old) return;
    fingers.set(ev.pointerId, p);
    if (fingers.size >= 2 && pinch) {
      const now = pinchOf(), spin = turn(pinch.a, now.a);
      dragBy(now.x - pinch.x, now.y - pinch.y);
      if (pinch.d > 10 && now.d > 10) { zoomAt(now.d / pinch.d, now.x, now.y); }
      const twist = pinch.twist + spin;
      if (abs(twist) > 0.14) { goal.az += spin; view.az = goal.az; }
      Object.assign(view, { ppm: goal.ppm, x: goal.x, z: goal.z });
      pinch = { ...now, twist };
      return;
    }
    if (!drag) return;
    if (!drag.far && hypot(p.x - drag.from.x, p.y - drag.from.y) < (ev.pointerType === 'mouse' ? 5 : 11)) return;
    drag.far = true;
    if (drag.rotate) { goal.az -= (p.x - old.x) * 0.008; view.az = goal.az; touched = true; invalidate(); }
    else dragBy(p.x - old.x, p.y - old.y);
  });
  const lift = ev => {
    const p = fingers.get(ev.pointerId);
    fingers.delete(ev.pointerId);
    if (fingers.size < 2) pinch = null;
    if (fingers.size || !drag) return;
    const click = ev.type === 'pointerup' && !drag.far && drag.primary && !drag.rotate;
    drag = null;
    if (click && p) emit('pick', { ...hitAt(p.x, p.y) });
  };
  on(canvas, 'pointerup', lift); on(canvas, 'pointercancel', lift);
  on(canvas, 'pointerleave', () => { pointer = null; });
  on(canvas, 'contextmenu', ev => ev.preventDefault());
  on(canvas, 'wheel', ev => {
    ev.preventDefault();
    const p = at(ev), step = ev.deltaY * (ev.deltaMode === 1 ? 24 : ev.deltaMode === 2 ? 400 : 1) * (ev.ctrlKey ? 0.008 : 0.0016);
    zoomAt(Math.exp(-clamp(step, -0.6, 0.6)), p.x, p.y);
  }, { passive: false });
  const KEYS = {
    ArrowLeft: () => pan(-2, 0), ArrowRight: () => pan(2, 0), ArrowUp: () => pan(0, -2.6), ArrowDown: () => pan(0, 2.6),
    a: () => pan(-2, 0), d: () => pan(2, 0), w: () => pan(0, -2.6), s: () => pan(0, 2.6),
    q: () => rotate(-1), e: () => rotate(1), '+': () => zoom(1.25), '=': () => zoom(1.25), '-': () => zoom(0.8), Home: () => { touched = false; home(); },
  };
  on(canvas, 'keydown', ev => {
    const key = ev.key.length === 1 ? ev.key.toLowerCase() : ev.key;
    if (ev.ctrlKey || ev.metaKey || ev.altKey || !Object.hasOwn(KEYS, key)) return;
    ev.preventDefault(); KEYS[key]();
  });
  function pan(dx, dz) {
    const r = right(goal.az), n = near(goal.az);
    goal.x += r.x * dx + n.x * dz; goal.z += r.z * dx + n.z * dz;
    follow = null; touched = true; settle(); invalidate();
  }
  function rotate(steps) { goal.az = (round((goal.az - Math.PI / 4) / QUARTER) + steps) * QUARTER + Math.PI / 4; touched = true; invalidate(); }
  function zoom(factor) { if (factor > 0) zoomAt(factor, centreX(), centreY()); }
  function focus(what = {}) {
    if (what.ship != null) {
      const s = ships.get(what.ship);
      if (!s?.visible) return false;
      follow = s.id; goal.ppm = max(goal.ppm, 62);
    } else if (what.op != null) {
      if (seating.slot(what.op) == null) return false;
      follow = null; Object.assign(goal, table(what.op)); goal.ppm = max(goal.ppm, 58);
    } else if (what.room != null) {
      const r = Object.hasOwn(layout.rooms, what.room) && layout.rooms[what.room];
      if (!r) return false;
      follow = null; goal.x = r.x; goal.z = r.z;
      goal.ppm = min((W - insets.left - insets.right), (H - insets.top - insets.bottom) / SIN) / ((r.x1 - r.x0 + r.z1 - r.z0) * Math.SQRT1_2 + 1);
    } else { touched = false; home(); return true; }
    touched = true; settle(); invalidate();
    return true;
  }

  // ---------- tags ----------
  /** Where her bubble is drawn: above her head, kept inside the view sideways. */
  function bubbleRect(s) {
    const { w, h } = s.bubble, p = project({ x: s.holder.position.x, y: s.tall + 0.2, z: s.holder.position.z });
    return { x: clamp(p.x - w / 2, 6, max(6, W - w - 6)), y: p.y - h - 6, w, h };
  }
  let tidied = 0;
  function placeLabels(now) {
    const scale = round(clamp(view.ppm / 42, 0.86, 1.25) * 20) / 20, focused = document.activeElement;
    for (const l of labels) {
      const s = l.hit.type === 'ship' ? ships.get(l.hit.id) : null;
      const should = s ? s.visible && !s.bubble : true;
      if (should !== l.on || !l.placed) { l.on = should; l.placed = true; l.el.style.display = should ? '' : 'none'; }
      if (!should) continue;
      if (!l.w || l.scale !== scale) { l.el.style.fontSize = s?.marker ? '' : `${(12 * scale).toFixed(1)}px`; l.w = l.el.offsetWidth; l.h = l.el.offsetHeight; l.scale = scale; }
      const p = project(l.anchor());
      l.x = p.x - l.w / 2; l.y = p.y - l.h;
      const hot = hovered && hovered.type === l.hit.type && hovered.id === l.hit.id;
      if (hot !== l.hot) { l.hot = hot; l.el.classList.toggle('hot', !!hot); }
      const css = `translate(${round(l.x)}px,${round(l.y)}px)`;
      if (css !== l.shown) { l.shown = css; l.el.style.transform = css; }
    }
    for (const s of ships.values()) if (s.bubble) {
      const b = s.bubble, r = bubbleRect(s);
      const css = `translate(${round(r.x)}px,${round(r.y)}px)`;
      if (css !== b.shown) { b.shown = css; b.el.style.transform = css; }
    }
    if (now - tidied < 140 && !still) return;
    tidied = now;
    // Where tags would overlap, the one that matters more stays.
    const rank = l => (l.el.classList.contains('alert') ? 0 : l.hot || l.el === focused ? 1 : l.hit.id === follow && l.hit.type === 'ship' ? 2 : l.hit.type === 'op' ? 3 : l.hit.type === 'board' ? 4 : 5);
    const kept = [...ships.values()].filter(s => s.bubble).map(bubbleRect);
    for (const l of [...labels].filter(x => x.on).sort((a, b) => rank(a) - rank(b))) {
      const clash = kept.some(o => l.x < o.x + o.w + 1 && l.x + l.w + 1 > o.x && l.y < o.y + o.h && l.y + l.h > o.y);
      const hide = rank(l) > 1 && (clash || (rank(l) === 5 && view.ppm < 15));
      if (hide !== l.hidden) { l.hidden = hide; l.el.classList.toggle('faint', hide); }
      if (!hide) kept.push(l);
    }
  }

  // ---------- frames ----------
  let raf = 0, last = 0, lastRender = 0, frames = [], slow = 0, cost = 0;
  const m4 = new THREE.Matrix4();
  function frame(now) {
    raf = requestAnimationFrame(frame);
    // A stroll is no reason to hurry: someone is nearly always on one.
    const walkers = [...ships.values()].some(s => s.walking && !s.stroll);
    const lively = walkers || drag || fingers.size || ['x', 'z', 'az', 'ppm'].some(k => goal[k] !== view[k]) || nightK !== nightGoal;
    // Nobody on an errand and the camera at rest: half the frames are enough. Reduced motion: draw only what changed.
    if (still && !dirty && !lively && !shadowsStale) { updateHover(); if (!dirty) { last = now; return; } }
    if (!lively && !dirty && now - lastRender < 30) return;
    const dt = min(0.1, (now - (last || now)) / 1000), begun = performance.now();
    last = now; dirty = false;
    if (!still) { clock += dt; rooms.setTime(clock); }
    if (nightK !== nightGoal) { nightK = still ? nightGoal : nightK < nightGoal ? min(nightGoal, nightK + dt / 1.4) : max(nightGoal, nightK - dt / 1.4); rooms.setNight(nightK); }
    moveCamera(dt);
    let shown = 0;
    for (const s of ships.values()) {
      stepShip(s, dt);
      if (!s.visible) continue;
      const p = project(s.holder.position), margin = 2.5 * view.ppm;
      if (s.char && p.x > -margin && p.y > -margin && p.x < W + margin && p.y < H + margin) s.char.update(still ? 0 : dt);
      if (shown < MAX) blobs.setMatrixAt(shown++, m4.makeTranslation(s.holder.position.x, 0.04, s.holder.position.z));
    }
    blobs.count = shown; blobs.instanceMatrix.needsUpdate = true;
    updateHover();
    const target = hovered?.type === 'ship' ? ships.get(hovered.id)?.holder.position : hovered?.type === 'op' && seating.slot(hovered.id) != null ? table(hovered.id) : null;
    hoverRing.visible = !!target;
    if (target) { hoverRing.position.set(target.x, 0.06, target.z); hoverRing.scale.setScalar(hovered.type === 'op' ? 3.1 : 0.9); }
    placeLabels(now);
    if (shadowsStale || (quality.shadows && shown)) {
      if (!quality.shadows) for (const s of ships.values()) s.holder.visible = false; // the building alone, once
      renderer.shadowMap.needsUpdate = true;
      if (!quality.shadows) { rooms.sun.castShadow = true; shadowPass(); for (const s of ships.values()) s.holder.visible = s.visible; }
      shadowsStale = false;
    }
    renderer.render(scene, camera);
    cost += (performance.now() - begun - cost) * 0.1;
    const gap = now - lastRender;
    lastRender = now; frames.push(now);
    while (frames.length && now - frames[0] > 1000) frames.shift();
    slow = lively && gap > 30 && gap < 400 ? slow + 1 : max(0, slow - 0.5);
    if (slow > 45) { slow = 0; lighten(); }
  }
  /** Renders the shadow map without the ships; the picture that follows reuses it. */
  function shadowPass() { renderer.render(scene, camera); renderer.shadowMap.needsUpdate = false; }
  function lighten() {
    if (quality.shadows) { quality.shadows = false; shadowsStale = true; }
    else if (quality.ratio > 1) { quality.scale *= 0.8; resize(); }
  }
  const wake = () => { cancelAnimationFrame(raf); raf = 0; if (!asleep() && !disposed) { last = 0; lastRender = performance.now(); frames = []; dirty = true; raf = requestAnimationFrame(frame); } };
  const endWalks = () => { for (const s of ships.values()) if (s.walking) walk(s, s.leaving ? layout.door : s.spot); };
  on(document, 'visibilitychange', () => {
    // Nobody watches: end the walks at once, so that what is shown on return is true.
    if (document.hidden) endWalks();
    wake();
  });
  on(canvas, 'webglcontextrestored', () => { shadowsStale = true; invalidate(); });
  const watcher = new ResizeObserver(resize);
  watcher.observe(canvas);
  resize(); wake();

  return {
    setShips, setOperations, moveTo, setActivity, setVisible, setMarker, bubble, focus, rotate, zoom, pan, setBoard,
    /** Nobody would see a walk: reduced motion, hidden page or covered scene. */
    isStill: instantly,
    setNight(on) { nightGoal = on ? 1 : 0; if (still || performance.now() - started < 1500) { nightK = nightGoal; rooms.setNight(nightK); } invalidate(); },
    setReducedMotion(on) {
      still = !!on; overlay.classList.toggle('still', still);
      if (still) endWalks();
      invalidate();
    },
    /** The scene is wholly covered: no frames until resumed, same rules as a hidden page. */
    setPaused(on) {
      if (paused === !!on || disposed) return;
      paused = !!on;
      if (paused) endWalks();
      wake();
    },
    /** Pixels covered by panels on each side: the view centres on what remains. */
    setInsets(next) { insets = { left: 0, right: 0, top: 0, bottom: 0, ...next }; if (!touched && follow == null) home(); invalidate(); },
    on(kind, fn) { listeners[kind].add(fn); return () => listeners[kind].delete(fn); },
    stats: () => ({ fps: frames.filter(t => performance.now() - t < 1000).length, drawCalls: renderer.info.render.calls, triangles: renderer.info.render.triangles, frameMs: +cost.toFixed(2), pixelRatio: quality.ratio, movingShadows: quality.shadows }),
    dispose() {
      if (disposed) return;
      disposed = true; cancelAnimationFrame(raf); watcher.disconnect();
      for (const f of undo) f();
      for (const s of ships.values()) removeShip(s);
      ships.clear(); rooms.dispose(); overlay.remove(); style.remove(); blobs.dispose();
      for (const x of [blobGeo, blobMat, gold, ink, ...markGeo, ringGeo, hoverRing.material]) x.dispose();
      renderer.dispose();
    },
  };
}
