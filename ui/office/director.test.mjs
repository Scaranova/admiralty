// node --test ui/office/
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { createDirector, decide } from './director.js';
import { createStore } from './store.js';

const SHIPS = [{ id: 1, name: 'Nagato' }, { id: 2, name: 'Musashi' }, { id: 3, name: 'Atago' }];
const [nagato, musashi] = SHIPS;
const states = o => new Map(Object.entries(o).map(([k, [state, detail = '']]) => [k, { state, detail }]));
const of = (st, attention = [], recent = [], ship = musashi) => decide(ship, states(st), attention, recent, SHIPS);
const tick = () => new Promise(r => setImmediate(r));

test('each real state has one activity and place', () => {
  const rows = [
    [{}, 'off', { room: 'lounge' }],
    [{ '2:1': ['docked'] }, 'off', { room: 'lounge' }],
    [{ '2:1': ['standby'] }, 'idle', { room: 'lounge' }],
    [{ '2:1': ['thinking'] }, 'think', { room: 'desk' }],
    [{ '2:1': ['working', '🔧 edits src/main.rs'] }, 'work', { room: 'desk' }],
    [{ '2:1': ['working', 'review: four passes'] }, 'review', { room: 'review' }],
    [{ '2:1': ['error', 'usage limit'] }, 'damaged', { room: 'dock' }],
    [{ '2:1': ['waiting', 'question to the Admiral'] }, 'attention', { room: 'front' }],
    [{ '2:1': ['waiting', 'asks @Admiral: ▶ rm x'] }, 'attention', { room: 'front' }],
    [{ '2:1': ['waiting', 'asks @Atago: ▶ cargo test'], '3:1': ['working'] }, 'wait', { ship: 3 }],
    [{ '2:1': ['waiting', 'asks @Atago: ▶ cargo test'] }, 'wait', { room: 'desk' }],
  ];
  for (const [st, activity, target] of rows) {
    const d = of(st);
    assert.deepEqual([d.activity, d.target], [activity, target], JSON.stringify(st));
  }
});

test('a ship in several operations shows the most pressing one', () => {
  const all = { '2:1': ['standby'], '2:2': ['waiting', 'asks @Atago: x'], '2:3': ['thinking'], '2:4': ['working'], '2:5': ['error'] };
  for (const [op, activity] of [[5, 'damaged'], [4, 'work'], [3, 'think'], [2, 'wait'], [1, 'idle']]) {
    const d = of(all);
    assert.deepEqual([d.activity, d.op], [activity, op]);
    delete all[`2:${op}`];
  }
});

test('what awaits the Admiral comes before everything, but not from a ship off duty', () => {
  const list = [{ id: 9, op: 7, ship: 2, kind: 'question', text: 'Which port?' }];
  for (const st of [{ '2:7': ['waiting'] }, { '2:7': ['thinking'], '2:1': ['error'] }, { '2:7': ['standby'], '2:1': ['working'] }]) {
    const d = of(st, list, [{ from: 2, to: 1, op: 1, text: 'hi' }]);
    assert.deepEqual([d.activity, d.op, d.detail], ['attention', 7, 'Which port?']);
  }
  for (const st of [{}, { '2:7': ['docked'] }]) assert.equal(of(st, list).activity, 'off');
  assert.equal(of({ '2:7': ['docked'], '2:1': ['working'] }, list).activity, 'work');
  assert.equal(of({ '1:1': ['working'] }, list, [], nagato).activity, 'work');
});

function fakeScene() {
  const calls = [];
  const rec = name => (...a) => { calls.push([name, ...a]); };
  return {
    calls, moves: id => calls.filter(c => c[0] === 'moveTo' && c[1] === id).map(c => c[2]),
    setVisible: rec('setVisible'), setActivity: rec('setActivity'), setMarker: rec('setMarker'), isStill: () => calls.still, bubble: rec('bubble'),
    moveTo: (...a) => { calls.push(['moveTo', ...a]); return Promise.resolve(); },
  };
}

/** A daemon in memory: its snapshot, what awaits, and one socket. */
function fakeDaemon(init = {}) {
  const d = { snapshot: { ships: SHIPS, operations: [{ id: 1, kind: 'op', status: 'active' }], states: [], ...init },
              attention: [], sockets: [] };
  d.fetch = async path => ({ ok: true, json: async () => structuredClone(
    path === '/api/snapshot' ? d.snapshot : path === '/api/attention' ? d.attention : []) });
  d.WebSocket = class {
    constructor() { d.sockets.push(this); queueMicrotask(() => this.onopen?.()); }
    close() { this.onclose?.(); }
  };
  d.send = async v => { d.sockets.at(-1).onmessage({ data: JSON.stringify(v) }); await tick(); };
  return d;
}

// A director left running would keep the process alive with its stroll timer.
const started = [];
after(() => started.forEach(d => d.stop()));

async function setup(daemon) {
  const store = createStore({ fetch: daemon.fetch, WebSocket: daemon.WebSocket, url: () => 'ws://test/ws' });
  const scene = fakeScene();
  const director = createDirector({ store, scene });
  director.start();
  started.push(director);
  await store.start();
  await tick();
  return { store, scene, director };
}

test('a page opened late shows the current states and what already awaits', async () => {
  const daemon = fakeDaemon({ states: [{ ship: 1, op: 1, state: 'working', detail: 'x' }, { ship: 2, op: 1, state: 'waiting', detail: 'question to the Admiral' }] });
  daemon.attention = [{ id: 4, op: 1, ship: 2, kind: 'question', text: 'Which port?', at: 1 }];
  const { store, scene, director } = await setup(daemon);
  assert.deepEqual(store.attention(), [{ id: 4, op: 1, ship: 2, kind: 'question', text: 'Which port?' }]);
  assert.equal(director.describe(1).activity, 'work');
  assert.equal(director.describe(2).activity, 'attention');
  assert.equal(director.describe(3).activity, 'off');
  assert.deepEqual(scene.moves(2), [{ room: 'front' }]);
  assert.ok(scene.calls.some(c => c[0] === 'setVisible' && c[1] === 3 && c[2] === true), 'off duty, yet in the building');
  assert.ok(scene.calls.some(c => c[0] === 'setMarker' && c[1] === 2 && c[2] === 'attention'));

  // Answered: the daemon says so, and she goes back to work.
  daemon.attention = [];
  await daemon.send({ kind: 'state', ship: 2, op: 1, state: 'thinking', detail: '' });
  await daemon.send({ kind: 'attention' });
  assert.equal(director.describe(2).activity, 'think');
  assert.deepEqual(scene.moves(2).at(-1), { room: 'desk' });
  store.stop();
});

/** A scene where a walk ends only when the test says so. */
function walkingScene() {
  const scene = fakeScene(), walks = new Map();
  scene.moveTo = (id, place) => { scene.calls.push(['moveTo', id, place]); return new Promise(r => walks.set(id, r)); };
  scene.arrive = async id => { walks.get(id)(); await tick(); };
  return scene;
}

async function asking(t) {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const daemon = fakeDaemon({ states: [1, 2, 3].map(ship => ({ ship, op: 1, state: 'working', detail: 'x' })) });
  const store = createStore({ fetch: daemon.fetch, WebSocket: daemon.WebSocket, url: () => '' });
  const scene = walkingScene();
  const director = createDirector({ store, scene });
  director.start();
  started.push(director);
  await store.start();
  await tick();
  const says = (state, detail = '') => daemon.send({ kind: 'state', ship: 2, op: 1, state, detail });
  return {
    scene, director, store,
    asks: who => says('waiting', `asks @${who}: ▶ cargo test`),
    answered: () => says('working', 'x'),
    recalled: () => says('docked'),
    wait: async ms => { t.mock.timers.tick(ms); await tick(); },
    last: () => scene.moves(2).at(-1),
    activity: () => scene.calls.filter(c => c[0] === 'setActivity' && c[1] === 2).at(-1)[2],
  };
}

test('an answer that comes at once: she still walks there, stays a moment, and goes back', async t => {
  const a = await asking(t);
  await a.asks('Atago');
  await a.answered();
  assert.equal(a.director.describe(2).activity, 'work', 'the lists say what is true at once');
  assert.deepEqual([a.activity(), a.last()], ['wait', { ship: 3 }]);
  await a.wait(5000);
  assert.deepEqual(a.last(), { ship: 3 }, 'not there yet');
  await a.scene.arrive(2);
  await a.wait(999);
  assert.deepEqual(a.last(), { ship: 3 });
  await a.wait(1);
  assert.deepEqual([a.activity(), a.last()], ['work', { room: 'desk' }]);
  a.store.stop();
});

test('an answer that comes on the way, from the Admiral: the walk ends, the marker goes at once', async t => {
  const a = await asking(t);
  await a.asks('Admiral');
  assert.deepEqual(a.last(), { room: 'front' });
  await a.wait(500);
  await a.answered();
  assert.deepEqual([a.activity(), a.last()], ['attention', { room: 'front' }]);
  assert.equal(a.scene.calls.filter(c => c[0] === 'setMarker' && c[1] === 2).at(-1)[2], null);
  await a.scene.arrive(2);
  await a.wait(1000);
  assert.deepEqual([a.activity(), a.last()], ['work', { room: 'desk' }]);
  a.store.stop();
});

test('requests in a row: one trip to the same ship, a new one is visited next', async t => {
  const a = await asking(t);
  const trips = () => a.scene.moves(2).slice(1);
  for (const who of ['Atago', 'Atago', 'Nagato', 'Nagato']) { await a.asks(who); await a.answered(); }
  await a.scene.arrive(2);
  await a.wait(1000);
  await a.scene.arrive(2);
  await a.wait(1000);
  assert.deepEqual(trips(), [{ ship: 3 }, { ship: 1 }, { room: 'desk' }]);
  // Asked again when she already stands there: a moment more, not the long give-up delay.
  await a.asks('Atago');
  await a.scene.arrive(2);
  await a.wait(1000);
  await a.asks('Atago');
  await a.answered();
  await a.wait(1000);
  assert.deepEqual(a.last(), { room: 'desk' });
  a.store.stop();
});

test('no walk to hold when nobody would see it, and none for a ship gone off duty', async t => {
  const a = await asking(t);
  a.scene.calls.still = true;
  await a.asks('Atago');
  await a.answered();
  assert.deepEqual(a.last(), { room: 'desk' });
  a.scene.calls.still = false;
  await a.asks('Atago');
  await a.recalled();
  assert.deepEqual([a.activity(), a.last()], ['off', { room: 'lounge' }]);
  a.store.stop();
});

test('idle ships stroll one at a time, stop for work, and rest in the lounge after it', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const daemon = fakeDaemon({ operations: [] });
  const { store, scene, director } = await setup(daemon);
  const count = () => SHIPS.map(s => scene.moves(s.id).length);
  const total = () => count().reduce((a, b) => a + b);
  assert.deepEqual(count(), [1, 1, 1], 'all are there with no operation');
  for (let n = 4; n < 24; n++) {
    t.mock.timers.tick(3000);
    await tick();
    assert.ok(total() >= n && total() <= n + 2, `${total()} moves, expected about ${n}`);
  }
  const places = new Set(SHIPS.flatMap(s => scene.moves(s.id)).map(p => p.room));
  for (const room of places) assert.ok(['lounge', 'corridor', 'command', 'archive'].includes(room), room);

  scene.calls.still = true;
  const before = total();
  t.mock.timers.tick(60000);
  assert.equal(total(), before, 'nobody watches: nobody walks');
  scene.calls.still = false;

  await daemon.send({ kind: 'state', ship: 2, op: 1, state: 'working', detail: '' });
  assert.deepEqual(scene.moves(2).at(-1), { room: 'desk' });
  const hers = scene.moves(2).length;
  for (let n = 0; n < 20; n++) { t.mock.timers.tick(3000); await tick(); }
  assert.equal(scene.moves(2).length, hers, 'work keeps her at her desk');
  await daemon.send({ kind: 'state', ship: 2, op: 1, state: 'standby', detail: '' });
  assert.deepEqual(scene.moves(2).at(-1), { room: 'lounge' });
  for (let n = 0; n < 40; n++) { t.mock.timers.tick(3000); await tick(); }
  assert.ok(scene.moves(2).length > hers + 1, 'and she strolls again');

  director.stop();
  const end = total();
  t.mock.timers.tick(60000);
  assert.equal(total(), end);
  store.stop();
});

test('a message between ships is a short walk, and follows the recipient', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const daemon = fakeDaemon({ states: [{ ship: 1, op: 1, state: 'standby', detail: '' }, { ship: 2, op: 1, state: 'working', detail: '📡 send_message' }] });
  const { store, scene, director } = await setup(daemon);
  await daemon.send({ kind: 'message', message: { id: 1, op: 1, author: '2', kind: 'text', body: '→ @Nagato: branch is ready' } });
  assert.equal(director.describe(2).activity, 'talk');
  assert.deepEqual(scene.moves(2).at(-1), { ship: 1 });
  assert.ok(scene.calls.some(c => c[0] === 'bubble' && c[1] === 2 && c[2] === 'branch is ready'));

  const before = scene.moves(2).length;
  await daemon.send({ kind: 'state', ship: 1, op: 1, state: 'thinking', detail: '' });
  assert.equal(scene.moves(2).length, before + 1, 'she follows @Nagato to the desk');

  t.mock.timers.tick(4000);
  assert.equal(director.describe(2).activity, 'work');
  assert.deepEqual(scene.moves(2).at(-1), { room: 'desk' });
  store.stop();
});

test('a message that needs no walk shows its bubble and lasts as long as another', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const daemon = fakeDaemon({ states: [{ ship: 1, op: 1, state: 'standby', detail: '' }, { ship: 2, op: 1, state: 'working', detail: '' }] });
  const { store, scene, director } = await setup(daemon);
  const say = body => daemon.send({ kind: 'message', message: { id: 1, op: 1, author: '2', kind: 'text', body } });
  const bubbled = text => scene.calls.some(c => c[0] === 'bubble' && c[1] === 2 && c[2] === text);

  // A second message, 3 s after she arrived: 4 s more, and no second walk.
  await say('→ @Nagato: one');
  t.mock.timers.tick(3000);
  const walks = scene.moves(2).length;
  await say('→ @Nagato: two');
  assert.ok(bubbled('two'));
  assert.equal(scene.moves(2).length, walks);
  t.mock.timers.tick(3999);
  assert.equal(director.describe(2).activity, 'talk');
  t.mock.timers.tick(1);
  assert.equal(director.describe(2).activity, 'work');
  await tick();

  // To an absent ship, from the desk she already sits at.
  await say('→ @Atago: three');
  assert.ok(bubbled('three'));
  assert.equal(director.describe(2).activity, 'talk');
  t.mock.timers.tick(4000);
  assert.equal(director.describe(2).activity, 'work');
  store.stop();
});

test('ordinary text is no conversation', async () => {
  const daemon = fakeDaemon({ states: [{ ship: 2, op: 1, state: 'working', detail: '' }] });
  const { store, director } = await setup(daemon);
  for (const [author, body] of [['2', 'I told @Nagato: done'], ['admiral', '→ @Nagato: x'], ['2', '→ @Nobody: x']]) {
    await daemon.send({ kind: 'message', message: { id: 1, op: 1, author, kind: 'text', body } });
    assert.equal(director.describe(2).activity, 'work');
  }
  store.stop();
});

test('a pause sends everyone off duty, and shells keep a ship at her desk', async () => {
  const daemon = fakeDaemon({ states: [{ ship: 2, op: 1, state: 'standby', detail: '' }],
                              shells: [{ ship: 2, op: 1, shells: [{ label: 'Tests (~10 min)', since: 1 }] }] });
  const { store, director } = await setup(daemon);
  assert.deepEqual(director.describe(2), { activity: 'work', op: 1, detail: '⏳ Tests (~10 min)' });
  await daemon.send({ kind: 'paused', at: 5 });
  await daemon.send({ kind: 'shells', ship: 2, op: 1, shells: [] });
  await daemon.send({ kind: 'state', ship: 2, op: 1, state: 'docked', detail: '' });
  assert.equal(store.state.paused, 5);
  assert.equal(director.describe(2).activity, 'off');
  store.stop();
});

test('a lost daemon drops the old states, a reconnection reads them again', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const daemon = fakeDaemon({ states: [{ ship: 2, op: 1, state: 'working', detail: '' }] });
  const { store, scene, director } = await setup(daemon);
  const sockets = daemon.sockets;
  sockets.at(-1).onclose();
  assert.equal(store.state.connected, false);
  assert.equal(director.describe(2).activity, 'work', 'one quick retry keeps the picture');
  t.mock.timers.tick(2000);
  const second = sockets.at(-1);
  second.onopen = null;
  second.onclose();
  assert.equal(director.describe(2).activity, 'unknown');
  assert.equal(director.describe(3).activity, 'unknown');
  assert.deepEqual(scene.moves(2).at(-1), { room: 'lounge' }, 'she leaves the desk, not the building');
  assert.ok(scene.calls.every(c => c[0] !== 'setVisible' || c[2] === true), 'nobody vanishes');
  assert.deepEqual(scene.calls.filter(c => c[0] === 'setActivity' && c[1] === 2).at(-1), ['setActivity', 2, 'off']);
  const walks = scene.moves(3).length;
  // Every retry hangs: the daemon stays out of reach while time passes.
  const hang = () => { if (sockets.at(-1) !== second) sockets.at(-1).onopen = null; };
  for (let n = 0; n < 60; n++) { t.mock.timers.tick(3000); hang(); await tick(); }
  assert.equal(director.describe(3).activity, 'unknown');
  assert.ok(scene.moves(3).length > walks, 'they still stroll');
  daemon.snapshot.states = [{ ship: 2, op: 1, state: 'thinking', detail: '' }];
  if (sockets.at(-1) !== second) sockets.at(-1).onclose();
  t.mock.timers.tick(2000);
  await tick();
  assert.equal(director.describe(2).activity, 'think');
  store.stop();
});

test('ships told of during a second load still reach the floor', async () => {
  const daemon = fakeDaemon();
  const answer = daemon.fetch;
  let release, asked = 0;
  const held = new Promise(r => { release = r; });
  daemon.fetch = async p => { if (p === '/api/snapshot' && !asked++) await held; return answer(p); };
  const store = createStore({ fetch: daemon.fetch, WebSocket: daemon.WebSocket, url: () => '' });
  // As the page does: the scene knows a ship once a `change` has brought her, and ignores what concerns others.
  const scene = fakeScene(), floor = new Set(), placed = new Set();
  store.on('change', () => store.state.ships.forEach(s => floor.add(s.id)));
  scene.setVisible = id => { if (floor.has(id)) placed.add(id); };
  const director = createDirector({ store, scene });
  director.start();
  started.push(director);
  const loaded = store.start();
  await tick();
  await daemon.send({ kind: 'operations' });
  release();
  await loaded;
  await tick();
  assert.equal(asked, 2);
  assert.deepEqual([...placed].sort(), [1, 2, 3]);
  store.stop();
});

test('an error left in a closed operation does not hold her at the dock', async () => {
  const daemon = fakeDaemon({ operations: [{ id: 1, kind: 'op', status: 'done' }, { id: 2, kind: 'op', status: 'active' }],
                              states: [{ ship: 2, op: 1, state: 'error', detail: 'usage limit' }, { ship: 3, op: 2, state: 'error', detail: 'x' }] });
  const { store, director } = await setup(daemon);
  assert.equal(director.describe(2).activity, 'off');
  assert.equal(director.describe(3).activity, 'damaged');
  store.stop();
});

test('what awaits the Admiral is told once, with the new list, and asked again after a failure', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  t.mock.method(console, 'error', () => {});
  const daemon = fakeDaemon();
  const { store } = await setup(daemon);
  const answer = daemon.fetch, told = [];
  let down = true;
  const flaky = createStore({ WebSocket: daemon.WebSocket, url: () => '',
    fetch: async p => (down && p === '/api/attention' ? { ok: false, status: 500 } : answer(p)) });
  flaky.on('attention', list => told.push(list));
  await flaky.start();
  await tick();
  daemon.attention = [{ id: 4, op: 1, ship: 2, kind: 'question', text: 'Which port?' }];
  await daemon.send({ kind: 'attention' });
  assert.deepEqual([told, flaky.attention()], [[], []]);
  down = false;
  t.mock.timers.tick(2000);
  await tick();
  assert.deepEqual([told, flaky.attention()], [[daemon.attention], daemon.attention]);
  store.stop();
  flaky.stop();
});

test('reloads that fail together are tried again once', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const log = t.mock.method(console, 'error', () => {}).mock;
  const daemon = fakeDaemon();
  const answer = daemon.fetch;
  let down = false, asked = 0;
  daemon.fetch = async p => {
    if (p === '/api/snapshot') { asked++; if (down) return { ok: false, status: 500 }; }
    return answer(p);
  };
  const { store } = await setup(daemon);
  down = true;
  for (let i = 0; i < 3; i++) daemon.sockets.at(-1).onmessage({ data: '{"kind":"operations"}' });
  await tick();
  for (let round = 0; round < 2; round++) {
    asked = 0;
    log.resetCalls();
    t.mock.timers.tick(2000);
    await tick();
    assert.deepEqual([asked, log.callCount()], [1, 1]);
  }
  asked = 0;
  store.stop();
  t.mock.timers.tick(2000);
  await tick();
  assert.equal(asked, 0);
});

test('an event received during a reload is not overwritten by it', async () => {
  const daemon = fakeDaemon();
  const { store } = await setup(daemon);
  const answer = daemon.fetch;
  let release;
  const held = new Promise(r => { release = r; });
  daemon.snapshot.states = [{ ship: 2, op: 1, state: 'thinking', detail: '' }];
  const slow = createStore({ WebSocket: daemon.WebSocket, url: () => '', fetch: async p => {
    const r = await answer(p);
    if (p === '/api/snapshot') await held;
    return r;
  } });
  const started = slow.start();
  await tick();
  await daemon.send({ kind: 'state', ship: 2, op: 1, state: 'working', detail: 'newer' });
  release();
  await started;
  assert.deepEqual(slow.state.states.get('2:1'), { state: 'working', detail: 'newer' });
  store.stop();
  slow.stop();
});
