// node --test ui/office/nav.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { buildLayout, solidParts, BASE_SLOTS } from './layout.js';
import { createGrid, createSeating } from './nav.js';

const dist = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);
const setup = (slots = 0) => {
  const layout = buildLayout(slots), grid = createGrid(layout);
  return { layout, grid, seating: createSeating(layout, grid) };
};
const allSeats = layout => [...Object.entries(layout.seats).flatMap(([room, l]) => l.map((s, i) => [`${room}#${i}`, s])),
  ...layout.tables.flatMap(t => t.seats.map((s, i) => [`table${t.slot}#${i}`, s]))];

for (const slots of [0, BASE_SLOTS + 5]) test(`every seat is reached from the door without crossing anything (${slots} tables)`, () => {
  const { layout, grid } = setup(slots);
  const bad = [];
  for (const [name, s] of allSeats(layout)) {
    if (!grid.isFree(s)) { bad.push(`${name} stands in the way of furniture`); continue; }
    const way = grid.path(layout.door, s);
    if (!way.length || dist(way.at(-1), s) > 1e-6) { bad.push(`${name} is out of reach`); continue; }
    let at = layout.door;
    for (const p of way) { if (!grid.clear(at, p)) bad.push(`${name}: walks through something`); at = p; }
    if (s.sit && dist(s, s.sit) > 1.1) bad.push(`${name}: the chair is too far from where she stands`);
  }
  assert.deepEqual(bad, []);
});

test('seats leave room for each other', () => {
  const seats = allSeats(setup().layout), bad = [];
  for (const [a, s] of seats) for (const [b, q] of seats) if (a < b && dist(s, q) < 0.6) bad.push(`${a} and ${b}`);
  assert.deepEqual(bad, []);
});

test('the way is short: straight in the open, walls walked around', () => {
  const { layout, grid } = setup();
  assert.equal(grid.path(layout.seats.front[0], layout.seats.front[1]).length, 1);
  const from = layout.seats.command[0], to = layout.tables[0].seats[0];
  let len = 0, at = from;
  for (const p of grid.path(from, to)) { len += dist(at, p); at = p; }
  assert.ok(len >= dist(from, to) && len < dist(from, to) * 2.2, `length ${len}`);
});

test('a place outside or inside furniture still gives a way, to the nearest floor', () => {
  const { layout, grid } = setup();
  assert.ok(grid.path({ x: 500, z: 500 }, layout.seats.desk[0]).length);
  assert.equal(grid.isFree(layout.tables[0]), false);
  assert.ok(grid.isFree(grid.nearest(layout.tables[0])));
});

test('a closed pocket is not walkable', () => {
  const r = { x0: 0, z0: 0, x1: 6, z1: 6 };
  const grid = createGrid({ bounds: r, inside: [r], door: { x: 0.5, z: 0.5 },
    blocks: [[3, 3, 5, 3.2], [3, 4.8, 5, 5], [3, 3, 3.2, 5], [4.8, 3, 5, 5]] });
  assert.equal(grid.isFree({ x: 4, z: 4 }), false);
  assert.ok(grid.isFree({ x: 1, z: 5 }));
});

test('holes split a wall', () => {
  assert.deepEqual(solidParts({ x0: 0, z0: 1, x1: 10, z1: 1, holes: [{ from: 3, to: 5 }] }), [[0, 1, 3, 1], [5, 1, 10, 1]]);
  assert.deepEqual(solidParts({ x0: 2, z0: 0, x1: 2, z1: 4 }), [[2, 0, 2, 4]]);
});

test('no two ships share a place, even past the last seat', () => {
  const { grid, seating } = setup(), bad = [];
  const ids = Array.from({ length: 24 }, (_, i) => i + 1);
  seating.setShips(ids);
  seating.setOperations([7]);
  for (const place of [{ room: 'lounge' }, { room: 'front' }, { room: 'review' }, { room: 'dock' }, { room: 'desk' }, { room: 'archive' }, { room: 'command' }, { op: 7 }]) {
    const spots = ids.map(id => seating.claim(id, place));
    spots.forEach((s, i) => {
      if (!grid.isFree(s)) bad.push(`${s.key} is not on the floor`);
      spots.slice(i + 1).forEach(q => { if (dist(s, q) < 0.59) bad.push(`${s.key} and ${q.key}`); });
    });
  }
  assert.deepEqual(bad, []);
});

test('she keeps her seat when sent where she is, and her desk for good', () => {
  const { seating } = setup();
  seating.setShips([1, 2, 3]);
  const desk = seating.claim(2, { room: 'desk' });
  const sofa = seating.claim(2, { room: 'lounge' });
  assert.equal(seating.claim(2, { room: 'lounge' }), sofa);
  seating.setShips([2, 3, 4]);
  assert.equal(seating.claim(2, { room: 'desk' }).key, desk.key);
  assert.notEqual(seating.claim(4, { room: 'desk' }).key, desk.key);
});

test('beside another ship: close, on the floor, facing her', () => {
  const { grid, seating } = setup();
  seating.setShips([1, 2, 3]);
  const host = seating.claim(1, { room: 'desk' });
  for (const id of [2, 3]) {
    const s = seating.claim(id, { ship: 1 }, host);
    assert.ok(grid.isFree(s) && dist(s, host) < 2, `${dist(s, host)}`);
    assert.ok(Math.abs(Math.sin(s.yaw) * (host.x - s.x) + Math.cos(s.yaw) * (host.z - s.z) - dist(s, host)) < 1e-6);
  }
  assert.equal(seating.claim(1, { ship: 1 }, host), null);
  assert.equal(seating.claim(1, { op: 99 }), null);
  assert.equal(seating.claim(1, { room: 'nowhere' }), null);
  assert.equal(seating.claim(1, { room: 'constructor' }), null);
});

test('operations keep their table; a full hall says so', () => {
  const { seating } = setup();
  assert.equal(seating.setOperations([5, 6, 7]), true);
  const slot = seating.slot(7);
  seating.setOperations([7, 8]);
  assert.equal(seating.slot(7), slot);
  assert.notEqual(seating.slot(8), slot);
  assert.equal(seating.setOperations(Array.from({ length: BASE_SLOTS + 1 }, (_, i) => i)), false);
});

test('a stroll goes to a free place other than hers', () => {
  const layout = buildLayout(0), seating = createSeating(layout, createGrid(layout));
  seating.setShips([1, 2, 3]);
  seating.claim(2, { room: 'archive' });
  let last = null;
  for (let n = 1; n < 40; n++) {
    const got = seating.claim(1, { room: 'archive', stroll: n });
    assert.ok(got.key.startsWith('archive#'));
    assert.notEqual(got.key, last);
    assert.notEqual(got.key, seating.at(2).key);
    last = got.key;
  }
  // More strollers than places: on the floor of the corridor, still on free ground.
  seating.setShips([...Array(20).keys()]);
  for (let id = 0; id < 20; id++) assert.ok(seating.claim(id, { room: 'corridor', stroll: 1 }));
});
