// The head-up display: the fleet list and search, what awaits the Admiral, the order board as real text,
// the usage gauge and the comfort switches. Ship text only ever goes through textContent.

const $ = id => document.getElementById(id);
const PHONE = '(max-width:640px)';
const TITLES = { fleet: 'Fleet', alerts: 'Awaiting you', orders: 'Order board' };
const ACTIVITY = { away: 'away', off: 'off duty', idle: 'on standby', think: 'thinking', work: 'working', review: 'reviewing',
                   attention: 'needs you', wait: 'waiting', damaged: 'damaged', talk: 'talking' };
const LIGHT = { auto: '🌗 Auto', day: '☀️ Day', night: '🌙 Night' };
const MOTION = { auto: '🎞️ Auto', reduce: '⏸️ Calm', full: '▶️ Full' };

/** A new element; `text` is set as text, never as markup. */
function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k === 'text') el.textContent = v;
    else if (k === 'onclick') el.addEventListener('click', v);
    else el.setAttribute(k, v === true ? '' : v);
  }
  el.append(...children.filter(Boolean));
  return el;
}

const rowKeys = root => [...root.querySelectorAll('[data-key]')].map(e => e.dataset.key).join();

/** Brings `old` up to date with `next`, keeping every element it can: a press must find its button on release. */
function patch(old, next) {
  if (old.nodeName !== next.nodeName || old.childNodes.length !== next.childNodes.length) return old.replaceWith(next);
  if (old.nodeType !== Node.ELEMENT_NODE) {
    if (old.nodeValue !== next.nodeValue) old.nodeValue = next.nodeValue;
    return;
  }
  for (const { name } of [...old.attributes]) if (name !== 'open' && !next.hasAttribute(name)) old.removeAttribute(name);
  for (const { name, value } of next.attributes) if (old.getAttribute(name) !== value) old.setAttribute(name, value);
  const fresh = [...next.childNodes];
  [...old.childNodes].forEach((child, i) => patch(child, fresh[i]));
}

const saved = (key, allowed) => {
  try { const v = localStorage.getItem(key); return Object.hasOwn(allowed, v) ? v : 'auto'; } catch { return 'auto'; }
};
const save = (key, v) => { try { localStorage.setItem(key, v); } catch { /* private window: not remembered */ } };

/**
 * `openShip(id, op?)` and `openOp(id)` show the conversation and focus the scene; `layout()` tells the page
 * that what covers the scene has changed; `makeRoom()` that the drawer has just opened.
 */
export function createHud({ store, scene, director, openShip, openOp, layout, makeRoom }) {
  const drawer = $('drawer'), body = $('drawer-body'), search = $('search'), phone = matchMedia(PHONE);
  const toggles = { fleet: $('hud-fleet'), alerts: $('hud-alerts'), orders: $('hud-orders') };
  let view = null, drawn = '', pending = false, waiting = 0, lost = false;

  const ships = () => store.state.ships || [];
  const activeOps = () => (store.state.operations || []).filter(o => o.kind === 'op' && o.status !== 'done');
  const opName = id => (store.state.operations || []).find(o => o.id === id)?.name || (id == null ? '' : `Operation ${id}`);
  const shipName = id => ships().find(s => s.id === id)?.name || `Ship ${id}`;

  // ---------- drawer ----------
  function show(next) {
    view = next;
    drawer.hidden = false;
    drawn = '';
    for (const [name, button] of Object.entries(toggles)) button.setAttribute('aria-expanded', String(name === view));
    $('drawer-title').textContent = TITLES[view];
    $('search-row').hidden = view !== 'fleet';
    render();
    body.scrollTop = 0;
    makeRoom?.();
    layout();
  }

  function close(refocus = false) {
    if (!view) return;
    const button = toggles[view];
    view = null;
    drawer.hidden = true;
    for (const b of Object.values(toggles)) b.setAttribute('aria-expanded', 'false');
    if (refocus) button.focus();
    layout();
  }

  /** Acting on an entry: on a narrow screen the list gets out of the way of what it opened. */
  function go(action) {
    if (innerWidth < 1000) { toggles[view]?.focus(); close(); }
    action();
  }

  const empty = text => h('p', { class: 'empty', text });

  function fleetData() {
    const q = search.value.trim().toLowerCase();
    const match = (...words) => !q || words.join(' ').toLowerCase().includes(q);
    const ops = activeOps().map(o => ({ id: o.id, name: String(o.name || `Operation ${o.id}`) })).filter(o => match(o.name));
    const list = ships().map(s => {
      const d = director.describe(s.id);
      return { id: s.id, name: s.name, role: s.role, color: s.color, activity: d.activity, op: d.op, where: d.op == null ? '' : opName(d.op) };
    }).filter(s => match(s.name, s.role, ACTIVITY[s.activity] || s.activity, s.where));
    // Those who are about come first, those who need him before all.
    const rank = s => (s.activity === 'attention' ? 0 : s.activity === 'away' || s.activity === 'off' ? 2 : 1);
    list.sort((a, b) => rank(a) - rank(b));
    return { ops, list };
  }

  function fleet({ ops, list }) {
    const opItem = o => h('li', {}, h('button', { type: 'button', class: 'row', 'data-key': `op${o.id}`, onclick: () => go(() => openOp(o.id)) },
      h('b', { text: o.name })));
    const shipItem = s => {
      const li = h('li', { class: s.activity },
        // No operation given: the one she is in at the click, since the row outlives her moves.
        h('button', { type: 'button', class: 'row', 'data-key': `ship${s.id}`, onclick: () => go(() => openShip(s.id)) },
          h('b', { text: s.name }),
          h('small', { text: [s.role, ACTIVITY[s.activity] || s.activity, s.where].filter(Boolean).join(' · ') })),
        s.activity !== 'away' && h('button', { type: 'button', class: 'locate', 'data-key': `find${s.id}`, 'aria-label': `Show ${s.name} on the floor`,
          title: 'Show on the floor', text: '◎', onclick: () => go(() => { scene.focus({ ship: s.id }); if (!view) $('scene').focus(); }) }));
      if (/^#[0-9a-f]{6}$/i.test(s.color || '')) li.style.setProperty('--c', s.color);
      return li;
    };
    if (!ops.length && !list.length) return [empty(search.value ? 'No ship or operation matches.' : 'No ship yet.')];
    return [
      ops.length && h('h3', { text: 'Operations' }), ops.length && h('ul', {}, ...ops.map(opItem)),
      list.length && h('h3', { text: 'Ships' }), list.length && h('ul', {}, ...list.map(shipItem)),
    ];
  }

  const alertData = () => store.attention().map(a => ({ ...a, who: shipName(a.ship), where: opName(a.op) }));

  function alerts(list) {
    if (!list.length) return [empty(lost ? 'Connection lost: what awaits you is unknown.' : 'Nothing awaits you.')];
    return [h('ul', {}, ...list.map(a => h('li', { class: 'attention' },
      h('button', { type: 'button', class: 'row', 'data-key': `alert${a.id}`, onclick: () => go(() => openShip(a.ship, a.op)) },
        h('b', { text: `${a.kind === 'permission' ? '🔐' : '❓'} ${a.who}` }),
        h('small', { text: `${a.kind === 'permission' ? 'permission' : 'question'} · ${a.where}` }),
        h('span', { class: 'quote', text: String(a.text || '').slice(0, 400) })))))];
  }

  const orderData = () => activeOps().map(o => ({ id: o.id, name: String(o.name || `Operation ${o.id}`),
    tasks: (store.state.tasks?.get(o.id) || []).map(t => ({ id: t.id, text: String(t.summary || t.title || ''), assignee: t.assignee || 'unassigned', status: t.status })) }))
    .filter(o => o.tasks.length);

  function orders(ops) {
    if (!ops.length) return [empty('No order posted.')];
    const item = t => h('li', { class: `task ${t.status === 'done' ? 'done' : ''}` },
      h('small', { text: `#${t.id} · ${t.assignee} · ${t.status}` }), h('span', { class: 'quote', text: t.text }));
    return ops.map(o => {
      const open = o.tasks.filter(t => t.status !== 'done'), done = o.tasks.filter(t => t.status === 'done');
      return h('section', {},
        h('h3', {}, h('button', { type: 'button', class: 'link', 'data-key': `board${o.id}`, text: o.name, onclick: () => go(() => openOp(o.id)) })),
        open.length ? h('ul', {}, ...open.map(item)) : empty('All orders done.'),
        done.length && h('details', { 'data-op': o.id }, h('summary', { 'data-key': `done${o.id}`, text: `${done.length} done` }), h('ul', {}, ...done.map(item))));
    });
  }

  /** Redraws the open view only when what it shows has changed; the keyboard stays where it was. */
  function render() {
    if (!view) return;
    const [data, draw] = view === 'fleet' ? [fleetData(), fleet] : view === 'alerts' ? [alertData(), alerts] : [orderData(), orders];
    const sig = JSON.stringify([view, lost, data]);
    if (sig === drawn) return;
    drawn = sig;
    const next = h('div', {}, ...draw(data));
    // Same rows in the same order: updated where they stand.
    if (rowKeys(body) === rowKeys(next) && body.childNodes.length === next.childNodes.length) {
      const fresh = [...next.childNodes];
      [...body.childNodes].forEach((child, i) => patch(child, fresh[i]));
      return;
    }
    const key = body.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    const unfolded = [...body.querySelectorAll('details[open]')].map(d => d.dataset.op);
    body.replaceChildren(...next.childNodes);
    for (const d of body.querySelectorAll('details')) d.open = unfolded.includes(d.dataset.op);
    if (key) (body.querySelector(`[data-key="${CSS.escape(key)}"]`) || (view === 'fleet' ? search : $('drawer-close'))).focus({ preventScroll: true });
  }

  // ---------- top bar ----------
  function usage() {
    const windows = store.state.usage?.info?.unifiedWindows;
    // An expired window is empty, even before the next usage event.
    const read = w => w && (w.resetsAt * 1000 < Date.now() ? 0 : w.utilization);
    const five = read(windows?.five_hour), week = read(windows?.seven_day), el = $('hud-usage');
    const pct = v => `${Math.round(v * 100)} %`;
    el.querySelector('.gauge').hidden = five == null;
    el.querySelector('i').style.width = `${Math.min(100, (five || 0) * 100)}%`;
    el.querySelector('.pct').textContent = [five != null && `⛽ ${pct(five)}`, store.state.paused && 'paused'].filter(Boolean).join(' · ');
    el.title = ['Plan usage', five != null && `5-hour window ${pct(five)}`, week != null && `week ${pct(week)}`].filter(Boolean).join(' · ');
    el.classList.toggle('high', five >= 0.7);
  }

  function badge() {
    const n = store.attention().length;
    $('hud-count').textContent = n || (lost ? '?' : '');
    toggles.alerts.classList.toggle('on', n > 0);
    toggles.alerts.setAttribute('aria-label', n ? `Awaiting you: ${n}` : `Awaiting you: ${lost ? 'unknown, connection lost' : 'nothing'}`);
    document.title = `${n ? `(${n}) ` : ''}Admiralty — Headquarters`;
    if (n > waiting) $('hud-live').textContent = `${n} ${n === 1 ? 'request awaits' : 'requests await'} you`;
    else if (!n) $('hud-live').textContent = '';
    waiting = n;
  }

  // ---------- comfort ----------
  let light = saved('office.light', LIGHT), motion = saved('office.motion', MOTION);
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  function daylight() {
    const hour = new Date().getHours(), night = light === 'night' || (light === 'auto' && (hour < 7 || hour >= 20));
    scene.setNight(night);
    $('hud-light').textContent = LIGHT[light];
    $('hud-light').setAttribute('aria-label', `Light: ${light === 'auto' ? `automatic, now ${night ? 'night' : 'day'}` : light}. Change`);
  }
  function moving() {
    scene.setReducedMotion(motion === 'auto' ? calm.matches : motion === 'reduce');
    $('hud-motion').textContent = MOTION[motion];
    $('hud-motion').setAttribute('aria-label', `Motion: ${motion === 'auto' ? 'as the system asks' : motion === 'reduce' ? 'reduced' : 'full'}. Change`);
  }
  const after = (all, v) => { const keys = Object.keys(all); return keys[(keys.indexOf(v) + 1) % keys.length]; };
  $('hud-light').addEventListener('click', () => { light = after(LIGHT, light); save('office.light', light); daylight(); });
  $('hud-motion').addEventListener('click', () => { motion = after(MOTION, motion); save('office.motion', motion); moving(); });
  calm.addEventListener('change', moving);

  // ---------- keyboard ----------
  for (const [name, button] of Object.entries(toggles))
    button.addEventListener('click', () => (view === name ? close() : show(name)));
  $('drawer-close').addEventListener('click', () => close(true));
  search.addEventListener('input', render);
  drawer.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      if (e.target === search && search.value) { search.value = ''; render(); } else close(true);
      return;
    }
    if (e.key === 'Enter' && e.target === search) { e.preventDefault(); body.querySelector('button')?.click(); return; }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const rows = [...body.querySelectorAll('button.row, summary')].filter(x => x.getClientRects().length);
    const at = rows.indexOf(document.activeElement.closest('li')?.querySelector('.row') || document.activeElement);
    if (!rows.length || (at < 0 && e.target !== search)) return;
    e.preventDefault();
    const next = at + (e.key === 'ArrowDown' ? 1 : -1);
    if (next < 0 && view === 'fleet') search.focus(); else rows[Math.max(0, Math.min(rows.length - 1, next))].focus();
  });
  document.addEventListener('keydown', e => {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.target.closest?.('input, textarea, select, [contenteditable]')) return;
    const open = { '/': 'fleet', n: 'alerts', b: 'orders' }[e.key];
    if (open) {
      e.preventDefault();
      show(open);
      (open === 'fleet' ? search : body.querySelector('button, summary') || $('drawer-close')).focus();
    } else if (e.key === 'Escape' && view) { e.preventDefault(); close(true); }
  });

  // ---------- the store ----------
  // Once per turn of the event loop, after the director has decided what everyone does.
  function refresh() {
    if (pending) return;
    pending = true;
    queueMicrotask(() => { pending = false; connection(); usage(); badge(); render(); });
  }
  // Written after the page's own 'change' handler has emptied the line.
  function connection() {
    if (lost) $('hud-status').textContent = 'Connection to Admiralty lost. Retrying…';
  }
  store.on('connection', () => { lost = true; refresh(); });
  // Back once everything has been read again.
  store.on('change', () => { if (store.state.connected) lost = false; });
  for (const kind of ['change', 'state', 'shells', 'attention', 'tasks', 'usage', 'paused', 'message']) store.on(kind, refresh);
  setInterval(() => { daylight(); usage(); }, 60_000);
  // A talk ends on the director's own clock, with no event from the store.
  setInterval(() => { if (view === 'fleet') render(); }, 2000);

  daylight();
  moving();
  refresh();

  return {
    show,
    close,
    /** Pixels the drawer takes from the scene. */
    insets() {
      if (!view) return {};
      return phone.matches ? { bottom: drawer.offsetHeight } : { left: drawer.offsetWidth + 8 };
    },
  };
}
