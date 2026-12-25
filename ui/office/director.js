// Turns the fleet's real state into what each character does. It only reads the store and calls the
// scene: no request, no token, and no activity that a state or an event does not support. Ships with nothing
// to do stroll about the building; that is only drawn.

/** How long a ship stays beside the one she wrote to, counted from her arrival. */
const TALK_MS = 4000;
/** And at most, should she never arrive (hidden tab, superseded walk). */
const TALK_MAX_MS = 20000;
/** How long she stays beside the one she asked for a permission, counted from her arrival. */
const ASK_MS = 1000;
/** She finishes that walk whatever comes, unless one of these takes her. */
const NO_ERRAND = new Set(['off', 'unknown', 'damaged']);
const BUBBLE_CHARS = 120;
/** One idle ship sets off each time, whatever their number: few walk at once, and the scene stays light. */
const STROLL_MS = [1200, 3000];
/** Where they stroll. Never the front rug, the dock or the review desk: being there means something. */
const STROLL_ROOMS = ['lounge', 'lounge', 'corridor', 'corridor', 'command', 'archive'];
// `unknown`: the daemon is out of reach. She stays in sight, off work, and nothing is claimed about her.
const IDLE = new Set(['idle', 'off', 'unknown']);

const RANK = { error: 5, working: 4, thinking: 3, waiting: 2, standby: 1 };
/** `→ @Name: text`, the line the daemon writes for a message between ships. */
const TO_SHIP = /^→ @([^:\n]+):\s*([\s\S]*)/;
const ASKS = /^asks @([^:]+):/;

const byName = (ships, name) => ships.find(s => s.name.toLowerCase() === name.trim().toLowerCase());

/** Her states, one per operation she has one in. */
function entries(shipId, states) {
  const out = [];
  for (const [k, v] of states) {
    const [ship, op] = k.split(':').map(Number);
    if (ship === shipId) out.push({ op, state: v.state, detail: v.detail || '' });
  }
  return out;
}

const present = (shipId, states) => entries(shipId, states).some(e => e.state !== 'docked');

/** Beside another ship if she is there to be joined, else from her own desk. */
const beside = (shipId, states) => shipId != null && present(shipId, states) ? { ship: shipId } : { room: 'desk' };

/**
 * The one thing a ship is doing, whatever the number of operations she is in.
 * `recent`: the ship-to-ship messages still being delivered, [{from, to, op, text}], oldest first.
 * `ships` (the snapshot's) is needed to find the ship a permission request is addressed to.
 * Returns {activity, op, target, detail}; `target` is a place for scene.moveTo. `off`: no session is open for her.
 */
export function decide(ship, states, attention, recent, ships = []) {
  const answer = (activity, op, target, detail) => ({ activity, op, target, detail });

  const mine = entries(ship.id, states).filter(e => e.state !== 'docked')
    .sort((a, b) => (RANK[b.state] || 0) - (RANK[a.state] || 0) || b.op - a.op);
  // Off duty, whatever she asked before: during a pause her question stays in the list, not on the front rug.
  const off = answer('off', null, { room: 'lounge' }, '');
  if (!mine.length) return off;

  const asked = attention.find(a => a.ship === ship.id && mine.some(e => e.op === a.op));
  if (asked) return answer('attention', asked.op, { room: 'front' }, asked.text || '');

  // Her state already says she asks the Admiral, though the list has not arrived yet.
  const toAdmiral = mine.find(e => e.state === 'waiting' &&
    (e.detail === 'question to the Admiral' || ASKS.exec(e.detail)?.[1] === 'Admiral'));
  if (toAdmiral) return answer('attention', toAdmiral.op, { room: 'front' }, toAdmiral.detail);

  const talk = recent.findLast(r => r.from === ship.id);
  if (talk) return answer('talk', talk.op, beside(talk.to, states), talk.text);

  const top = mine[0];
  switch (top.state) {
    case 'error': return answer('damaged', top.op, { room: 'dock' }, top.detail);
    case 'working': return top.detail.startsWith('review:')
      ? answer('review', top.op, { room: 'review' }, top.detail)
      : answer('work', top.op, { room: 'desk' }, top.detail);
    case 'thinking': return answer('think', top.op, { room: 'desk' }, top.detail);
    case 'waiting': {
      const name = ASKS.exec(top.detail)?.[1];
      return answer('wait', top.op, beside(name && byName(ships, name)?.id, states), top.detail);
    }
    case 'standby': return answer('idle', top.op, { room: 'lounge' }, top.detail);
    default: return off;
  }
}

/** Shells left running after her turn: her work is not over, as the chat shows it too. */
function withShells(states, shells) {
  const out = new Map(states);
  for (const [k, list] of shells) {
    const s = out.get(k)?.state;
    if (list?.length && (!s || s === 'standby' || s === 'docked')) out.set(k, { state: 'working', detail: `⏳ ${list[0].label}` });
  }
  return out;
}

export function createDirector({ store, scene, talkMs = TALK_MS, talkMaxMs = TALK_MAX_MS, askMs = ASK_MS, strollMs = STROLL_MS }) {
  let recent = [];              // messages being delivered
  const shown = new Map();      // ship id → what the scene was last told
  const decisions = new Map();  // ship id → decide()
  const strolls = new Map();    // idle ship id → where her stroll has taken her
  // Ship id → the permission walk she is on: {to: a ship id or 'Admiral', next: those asked since, arrived, timer}.
  // Only the drawing: the answer may well be there already, and `describe` says what is true.
  const errands = new Map();
  let offs = [], legs = 0, strolling = null;

  function end(talk) {
    if (!recent.includes(talk)) return;
    clearTimeout(talk.timer);
    recent = recent.filter(t => t !== talk);
    refresh();
  }

  function onMessage({ message: m }) {
    const from = Number(m.author);
    const found = m.kind === 'text' && Number.isInteger(from) && TO_SHIP.exec(m.body);
    if (!found) return;
    const to = byName(store.state.ships, found[1]);
    if (!to || to.id === from) return;
    for (const t of recent.filter(t => t.from === from)) clearTimeout(t.timer);
    recent = recent.filter(t => t.from !== from);
    const line = found[2].replace(/\s+/g, ' ').trim();
    const text = line.length > BUBBLE_CHARS ? line.slice(0, BUBBLE_CHARS) + '…' : line;
    const talk = { from, to: to.id, op: m.op, text, arrived: false };
    talk.timer = setTimeout(() => end(talk), talkMaxMs);
    recent.push(talk);
    scene.bubble(from, text, talkMs);
    refresh();
    // Already where this talk takes place: no walk, so no arrival to wait for.
    if (shown.get(from)?.there) arrived(from);
  }

  function drop(shipId) {
    clearTimeout(errands.get(shipId)?.timer);
    errands.delete(shipId);
  }

  /** Sets her off to `to`; `talkMaxMs` ends the walk should she never arrive. */
  function send(shipId, to, next) {
    drop(shipId);
    errands.set(shipId, { to, next, arrived: false, timer: setTimeout(() => done(shipId), talkMaxMs) });
  }

  /** Seen there long enough: on to the next one she asked meanwhile, else back to what she really does. */
  function done(shipId) {
    const [to, ...next] = errands.get(shipId).next;
    if (to == null) drop(shipId); else send(shipId, to, next);
    refresh();
    reached(shipId);
  }

  /** Where her errand takes her is where she stands: the short stay starts. */
  function reached(shipId) {
    const e = errands.get(shipId);
    if (!e || e.arrived || !shown.get(shipId)?.there) return;
    e.arrived = true;
    clearTimeout(e.timer);
    e.timer = setTimeout(() => done(shipId), askMs);
  }

  function onState(v) {
    const name = v.state === 'waiting' && ASKS.exec(v.detail || '')?.[1];
    const to = !name ? null : name === 'Admiral' ? name : byName(store.state.ships, name)?.id;
    // With nobody to see a walk, there is nothing to hold her for.
    if (to != null && to !== v.ship && !scene.isStill()) {
      const e = errands.get(v.ship);
      if (!e) send(v.ship, to, []);
      else if (to !== e.to && !e.next.includes(to)) e.next.push(to);
    }
    refresh();
    reached(v.ship);
  }

  /** Once she is beside the recipient, the conversation lasts `talkMs`. */
  function arrived(shipId) {
    if (errands.has(shipId)) return reached(shipId); // not at her talk's place yet
    const talk = recent.findLast(t => t.from === shipId);
    if (!talk || talk.arrived) return;
    talk.arrived = true;
    clearTimeout(talk.timer);
    talk.timer = setTimeout(() => end(talk), talkMs);
    scene.bubble(shipId, talk.text, talkMs);
  }

  function place(shipId, d, previous, drawn) {
    // A ship walking to another follows her when that one changes place.
    const at = d.target?.ship != null ? JSON.stringify(drawn.get(d.target.ship)?.target ?? null) : '';
    const where = JSON.stringify(d.target) + at;
    if (where !== previous?.where) {
      shown.get(shipId).there = false;
      Promise.resolve(scene.moveTo(shipId, d.target)).then(() => {
        const now = shown.get(shipId);
        if (now?.where !== where) return;
        now.there = true;
        arrived(shipId);
      });
    }
    return where;
  }

  const somewhere = () => ({ room: STROLL_ROOMS[Math.floor(Math.random() * STROLL_ROOMS.length)], stroll: ++legs });

  /** Sends one ship who is idle, at rest and in nobody's company to another place. */
  function stroll() {
    const [least, most] = strollMs;
    strolling = setTimeout(stroll, least + Math.random() * (most - least));
    if (scene.isStill()) return;
    const joined = new Set([...decisions.values()].map(d => d.target?.ship));
    for (const e of errands.values()) joined.add(e.to);
    const free = [...decisions].filter(([id, d]) => IDLE.has(d.activity) && shown.get(id)?.there && !joined.has(id) && !errands.has(id));
    if (!free.length) return;
    strolls.set(free[Math.floor(Math.random() * free.length)][0], somewhere());
    refresh();
  }

  function refresh() {
    const { ships, operations, states, shells } = store.state;
    // An error left in a closed operation is nobody's work any more: she would stand at the dock for good.
    const closed = new Set((operations || []).filter(o => o.status === 'done').map(o => o.id));
    const live = new Map([...states].filter(([k, v]) => !(v.state === 'error' && closed.has(Number(k.split(':')[1])))));
    const real = withShells(live, shells || new Map());
    const attention = store.attention();
    decisions.clear();
    for (const s of ships) {
      const d = store.state.known ? decide(s, real, attention, recent, ships)
        : { activity: 'unknown', op: null, target: { room: 'lounge' }, detail: '' };
      if (!IDLE.has(d.activity)) strolls.delete(s.id);
      else {
        // Found idle when the page opens: anywhere. After work: the lounge first.
        if (!shown.has(s.id)) strolls.set(s.id, somewhere());
        d.target = strolls.get(s.id) || d.target;
      }
      decisions.set(s.id, d);
    }
    for (const id of [...shown.keys()]) if (!decisions.has(id)) { shown.delete(id); strolls.delete(id); }
    const drawn = new Map();
    for (const [id, d] of decisions) {
      const e = errands.get(id);
      if (e && (NO_ERRAND.has(d.activity) || (e.to !== 'Admiral' && !decisions.has(e.to)))) drop(id);
      drawn.set(id, !errands.has(id) ? d : e.to === 'Admiral'
        ? { activity: 'attention', target: { room: 'front' } } : { activity: 'wait', target: { ship: e.to } });
    }
    for (const id of [...errands.keys()]) if (!decisions.has(id)) drop(id);
    for (const [id, d] of drawn) {
      const was = shown.get(id);
      // The marker calls the Admiral: it goes with the answer, though she may still be walking to him.
      const marked = decisions.get(id).activity === 'attention';
      const now = { activity: d.activity, marked, where: was?.where, there: was?.there };
      shown.set(id, now);
      if (!was) scene.setVisible(id, true);
      if (!was || was.activity !== d.activity) scene.setActivity(id, d.activity === 'unknown' ? 'off' : d.activity);
      if (!was || was.marked !== marked) scene.setMarker(id, marked ? 'attention' : null);
      now.where = place(id, d, was, drawn);
    }
  }

  return {
    start() {
      offs = ['change', 'shells', 'attention', 'paused'].map(k => store.on(k, refresh));
      offs.push(store.on('state', onState));
      offs.push(store.on('message', onMessage));
      refresh();
      strolling = setTimeout(stroll, strollMs[1]);
    },
    stop() {
      clearTimeout(strolling);
      offs.forEach(off => off());
      offs = [];
      recent.forEach(t => clearTimeout(t.timer));
      recent = [];
      for (const id of [...errands.keys()]) drop(id);
      shown.clear();
      strolls.clear();
    },
    describe(shipId) {
      const d = decisions.get(shipId);
      return d ? { activity: d.activity, op: d.op, detail: d.detail } : { activity: 'unknown', op: null, detail: '' };
    },
  };
}
