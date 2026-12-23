import test from 'node:test';
import assert from 'node:assert/strict';
import { createStore } from './store.js';

const SNAPSHOT = {
  ships: [{ id: 2, name: 'Yamato' }],
  operations: [{ id: 1, kind: 'op', status: 'active' }],
  states: [{ ship: 2, op: 1, state: 'waiting', detail: '' }],
};
const ANSWERS = {
  '/api/snapshot': SNAPSHOT,
  '/api/attention': [{ id: 9, op: 1, ship: 2, kind: 'permission', text: 'Bash' }],
  '/api/operations/1/tasks': [{ id: 5, title: 'Scout' }],
};

class Socket {
  constructor() { queueMicrotask(() => this.onopen()); }
  close() {}
}

test('no new ship is in the state before the change that announces it', async () => {
  // The orders answer last, so that 'attention' is told in the middle of the load.
  const fetch = async path => {
    if (path.endsWith('/tasks')) await new Promise(r => setTimeout(r, 20));
    return { ok: true, json: async () => structuredClone(ANSWERS[path]) };
  };
  const store = createStore({ fetch, WebSocket: Socket, url: () => 'ws://test' });
  const told = [];
  const note = kind => () => told.push([kind, store.state.ships.length, store.state.operations.length,
                                        store.state.states.size]);
  store.on('attention', note('attention'));
  store.on('change', note('change'));
  await store.start();
  store.stop();

  assert.deepEqual(told, [['attention', 0, 0, 0], ['change', 1, 1, 1]]);
  assert.equal(store.attention().length, 1);
  assert.deepEqual(store.state.tasks.get(1), ANSWERS['/api/operations/1/tasks']);
});

test('a lost connection is told even when there is nothing to forget', async () => {
  const fetch = async path => ({ ok: true, json: async () => (path === '/api/snapshot' ? {} : []) });
  let socket;
  class Lost extends Socket { constructor() { super(); socket = this; } }
  const store = createStore({ fetch, WebSocket: Lost, url: () => 'ws://test' });
  const told = [];
  store.on('connection', () => told.push(store.state.connected));
  await store.start();
  socket.onclose();
  socket.onclose();
  store.stop();

  assert.deepEqual(told, [false]);
});
