// node --test ui/office/
import { test } from 'node:test';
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
    [{}, 'away', null],
    [{ '2:1': ['docked'] }, 'away', null],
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

test('what awaits the Admiral comes before everything, but an absent ship stays absent', () => {
  const list = [{ id: 9, op: 7, ship: 2, kind: 'question', text: 'Which port?' }];
  for (const st of [{ '2:7': ['waiting'] }, { '2:7': ['thinking'], '2:1': ['error'] }, { '2:7': ['standby'], '2:1': ['working'] }]) {
    const d = of(st, list, [{ from: 2, to: 1, op: 1, text: 'hi' }]);
    assert.deepEqual([d.activity, d.op, d.detail], ['attention', 7, 'Which port?']);
  }
  for (const st of [{}, { '2:7': ['docked'] }]) assert.equal(of(st, list).activity, 'away');
  assert.equal(of({ '2:7': ['docked'], '2:1': ['working'] }, list).activity, 'work');
  assert.equal(of({ '1:1': ['working'] }, list, [], nagato).activity, 'work');
});

function fakeScene() {
  const calls = [];
  const rec = name => (...a) => { calls.push([name, ...a]); };
  return {
    calls, moves: id => calls.filter(c => c[0] === 'moveTo' && c[1] === id).map(c => c[2]),
    setVisible: rec('setVisible'), setActivity: rec('setActivity'), setMarker: rec('setMarker'), bubble: rec('bubble'),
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

async function setup(daemon) {
  const store = createStore({ fetch: daemon.fetch, WebSocket: daemon.WebSocket, url: () => 'ws://test/ws' });
  const scene = fakeScene();
  const director = createDirector({ store, scene });
  director.start();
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
  assert.equal(director.describe(3).activity, 'away');
  assert.deepEqual(scene.moves(2), [{ room: 'front' }]);
  assert.deepEqual(scene.moves(3), []);
  assert.ok(scene.calls.some(c => c[0] === 'setMarker' && c[1] === 2 && c[2] === 'attention'));

  // Answered: the daemon says so, and she goes back to work.
  daemon.attention = [];
  await daemon.send({ kind: 'state', ship: 2, op: 1, state: 'thinking', detail: '' });
  await daemon.send({ kind: 'attention' });
  assert.equal(director.describe(2).activity, 'think');
  assert.deepEqual(scene.moves(2).at(-1), { room: 'desk' });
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

test('a pause sends everyone home, and shells keep a ship at her desk', async () => {
  const daemon = fakeDaemon({ states: [{ ship: 2, op: 1, state: 'standby', detail: '' }],
                              shells: [{ ship: 2, op: 1, shells: [{ label: 'Tests (~10 min)', since: 1 }] }] });
  const { store, director } = await setup(daemon);
  assert.deepEqual(director.describe(2), { activity: 'work', op: 1, detail: '⏳ Tests (~10 min)' });
  await daemon.send({ kind: 'paused', at: 5 });
  await daemon.send({ kind: 'shells', ship: 2, op: 1, shells: [] });
  await daemon.send({ kind: 'state', ship: 2, op: 1, state: 'docked', detail: '' });
  assert.equal(store.state.paused, 5);
  assert.equal(director.describe(2).activity, 'away');
  store.stop();
});

test('a lost daemon drops the old states, a reconnection reads them again', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const daemon = fakeDaemon({ states: [{ ship: 2, op: 1, state: 'working', detail: '' }] });
  const { store, director } = await setup(daemon);
  const sockets = daemon.sockets;
  sockets.at(-1).onclose();
  assert.equal(store.state.connected, false);
  assert.equal(director.describe(2).activity, 'work', 'one quick retry keeps the picture');
  t.mock.timers.tick(2000);
  const second = sockets.at(-1);
  second.onopen = null;
  second.onclose();
  assert.equal(director.describe(2).activity, 'away');
  daemon.snapshot.states = [{ ship: 2, op: 1, state: 'thinking', detail: '' }];
  t.mock.timers.tick(2000);
  await tick();
  assert.equal(director.describe(2).activity, 'think');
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
