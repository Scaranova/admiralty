// The page's copy of the fleet, fed by /api/snapshot and /ws. Nothing here is invented: every value
// comes from the daemon.

const RETRY_MS = 2000;
/** Live messages kept per operation. History is the chat's business. */
const KEPT_MESSAGES = 100;

const key = x => `${x.ship}:${x.op}`;
const activeOps = ops => ops.filter(o => o.kind === 'op' && o.status !== 'done');

/**
 * `store.state`: {ships, operations, states, shells, usage, paused, tasks, messages, connected, known}.
 * `known`: `states` is what the daemon last said; false before the first answer and once it is out of reach.
 * `states` and `shells` are keyed "ship:op"; `tasks` and `messages` by operation id (`messages` holds only
 * what arrived since the page opened).
 * Kinds for `on`: 'change' (any reload), 'attention', 'connection' (an open connection was lost; the reload
 * that follows a reconnection tells 'change'), and the websocket kinds, each called after the state above is
 * up to date.
 */
export function createStore(env = {}) {
  const get = env.fetch || ((...a) => fetch(...a));
  const Socket = env.WebSocket || globalThis.WebSocket;
  const url = env.url || (() => `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`);

  const state = { ships: [], operations: [], states: new Map(), shells: new Map(), usage: null, paused: null,
                  tasks: new Map(), messages: new Map(), connected: false, known: false };
  const listeners = new Map();
  let waiting = [];          // what awaits the Admiral
  let attentionAsked = 0;    // only the answer to the latest request counts
  let loading = null;        // the reload under way
  let again = false;
  let early = [];            // events received during a reload: applied again on top of it
  let ws = null, retry = null, attentionRetry = null, reloadRetry = null, stopped = false, first = null;

  function emit(kind, value) {
    for (const fn of [...(listeners.get(kind) || [])]) {
      try { fn(value); } catch (e) { console.error(`store: a '${kind}' listener failed`, e); }
    }
  }

  async function json(path) {
    const r = await get(path);
    if (!r.ok) throw new Error(`${path}: ${r.status}`);
    return r.json();
  }

  async function loadAttention() {
    const n = ++attentionAsked;
    clearTimeout(attentionRetry);
    try {
      const list = await json('/api/attention');
      if (n !== attentionAsked || stopped) return;
      waiting = list;
      emit('attention', waiting);
    } catch (e) {
      console.error('store: what awaits the Admiral is unknown', e);
      if (n !== attentionAsked || stopped) return;
      attentionRetry = setTimeout(() => { if (state.connected) loadAttention(); }, RETRY_MS);
    }
  }

  async function loadTasks(op) {
    try { state.tasks.set(op, await json(`/api/operations/${op}/tasks`)); }
    catch (e) { console.error(`store: no orders for operation ${op}`, e); }
  }

  async function snapshot() {
    early = [];
    const d = await json('/api/snapshot');
    const ops = activeOps(d.operations || []);
    // Everything is fetched before the new lists are put in place: an 'attention' told meanwhile must not show
    // ships that no 'change' has announced yet (the scene would not know them, the director would not repeat).
    await Promise.all([loadAttention(), ...ops.map(o => loadTasks(o.id))]);
    state.ships = d.ships || [];
    state.operations = d.operations || [];
    state.states = new Map((d.states || []).map(x => [key(x), { state: x.state, detail: x.detail }]));
    state.known = true;
    state.shells = new Map((d.shells || []).map(x => [key(x), x.shells]));
    state.usage = d.usage || null;
    state.paused = d.paused ?? null;
    for (const op of [...state.tasks.keys()]) if (!ops.some(o => o.id === op)) state.tasks.delete(op);
    for (const op of [...state.messages.keys()]) if (!state.operations.some(o => o.id === op)) state.messages.delete(op);
    for (const v of early) apply(v);
  }

  /** Reloads everything; requests made meanwhile are merged into one more round. */
  function load() {
    if (loading) { again = true; return loading; }
    loading = (async () => {
      // Each round is told: the next one says 'attention' while it loads, about ships the page must already know.
      do { again = false; await snapshot(); emit('change', state); } while (again);
    })().finally(() => { loading = null; });
    return loading;
  }

  const reload = () => load().catch(e => {
    console.error('store: reload failed', e);
    // One retry for all who shared this load.
    clearTimeout(reloadRetry);
    if (!stopped) reloadRetry = setTimeout(() => { if (state.connected) reload(); }, RETRY_MS);
  });

  /** Keeps `state` up to date with one event. */
  function apply(v) {
    if (v.kind === 'state') state.states.set(key(v), { state: v.state, detail: v.detail });
    else if (v.kind === 'shells') state.shells.set(key(v), v.shells);
    else if (v.kind === 'usage') state.usage = v.usage;
    else if (v.kind === 'paused') state.paused = v.at ?? null;
  }

  function event(v) {
    if (loading) early.push(v);
    apply(v);
    if (v.kind === 'message') {
      const m = v.message, list = state.messages.get(m.op) || [];
      list.push(m);
      if (list.length > KEPT_MESSAGES) list.shift();
      state.messages.set(m.op, list);
    } else if (v.kind === 'update') {
      const m = state.messages.get(v.op)?.find(x => x.id === v.id);
      if (m) m.body = v.body;
    } else if (v.kind === 'reload') {
      state.messages.delete(v.op);
    }
    if (v.kind === 'tasks') { loadTasks(v.op).then(() => emit('tasks', v)); return; }
    // 'attention' is told once the new list is there.
    if (v.kind !== 'attention') emit(v.kind, v);
    if (v.kind === 'operations' || v.kind === 'brief' || v.kind === 'reload') reload();
    // /resume brings back the questions of before the pause without an 'attention' event of its own.
    else if (v.kind === 'attention' || v.kind === 'paused') loadAttention();
  }

  /** Nothing is known while the daemon is out of reach: old states would show work that may have stopped. */
  function forget() {
    if (!state.known) return;
    state.known = false;
    state.states.clear();
    state.shells.clear();
    waiting = [];
    emit('attention', waiting);
    emit('change', state);
  }

  function connect() {
    let opened = false;
    ws = new Socket(url());
    ws.onopen = () => {
      opened = true;
      state.connected = true;
      // After a restart of the daemon the old states are gone: everything is read again.
      load().then(() => { first?.resolve(); first = null; },
                  e => { first?.reject(e); first = null; reload(); });
    };
    ws.onmessage = e => {
      let v;
      try { v = JSON.parse(e.data); } catch { return; }
      // The event kind 'change' is the store's own.
      if (v && typeof v.kind === 'string' && v.kind !== 'change') event(v);
    };
    ws.onclose = () => {
      const was = state.connected;
      state.connected = false;
      if (stopped) return;
      // Told even when there is nothing to forget: an empty page must not read as "all quiet".
      if (was) emit('connection', false);
      // One quick retry keeps the picture; a second failure drops it.
      if (!opened) { forget(); first?.reject(new Error('no connection to Admiralty')); first = null; }
      retry = setTimeout(connect, RETRY_MS);
    };
  }

  return {
    state,
    start() {
      stopped = false;
      return new Promise((resolve, reject) => { first = { resolve, reject }; connect(); });
    },
    stop() {
      stopped = true;
      for (const t of [retry, attentionRetry, reloadRetry]) clearTimeout(t);
      ws?.close();
    },
    on(kind, fn) {
      if (!listeners.has(kind)) listeners.set(kind, new Set());
      listeners.get(kind).add(fn);
      return () => listeners.get(kind).delete(fn);
    },
    attention: () => waiting.map(({ id, op, ship, kind, text }) => ({ id, op, ship, kind, text })),
  };
}
