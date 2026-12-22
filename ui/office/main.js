// Wiring only: store -> scene and director, scene picks -> panel.
import { createStore } from './store.js';
import { createScene } from './scene.js';
import { createDirector } from './director.js';
import { createPanel } from './panel.js';
import * as characters from './characters.js';

const $ = id => document.getElementById(id);
const fail = (what, e) => { console.error(what, e); $('hud-status').textContent = what; };

const calm = matchMedia('(prefers-reduced-motion: reduce)');
const store = createStore();
let scene;
try {
  scene = createScene($('scene'), { characters, reducedMotion: calm.matches });
} catch (e) {
  fail('The 3D view cannot start here (WebGL needed). The chat view still works.', e);
  throw e;
}
calm.addEventListener('change', () => scene.setReducedMotion(calm.matches));

const activeOps = () => (store.state.operations || []).filter(o => o.kind === 'op' && o.status !== 'done');

function board() {
  scene.setBoard(activeOps().flatMap(o => store.state.tasks?.get(o.id) || []));
}

function usage() {
  const w = store.state.usage?.info?.unifiedWindows?.five_hour;
  // An expired window is empty, even before the next usage event.
  const used = w && (w.resetsAt * 1000 < Date.now() ? 0 : w.utilization);
  const el = $('hud-usage');
  el.textContent = [used != null && `⛽ ${Math.round(used * 100)} %`, store.state.paused && 'paused'].filter(Boolean).join(' · ');
  el.classList.toggle('high', used >= 0.7);
}

// Subscribed before the director: ships and tables exist when it moves them.
store.on('change', () => {
  scene.setShips(store.state.ships || []);
  scene.setOperations(activeOps());
  board();
  usage();
  $('hud-status').textContent = '';
});
store.on('tasks', board);
store.on('usage', usage);
store.on('paused', usage);

const director = createDirector({ store, scene });

const panelEl = $('panel');
const panel = createPanel(panelEl);
// The scene centres on what the bar and the panel leave free. On a phone the panel covers everything.
const phone = matchMedia('(max-width:640px)');
const frameView = () => scene.setInsets({ right: panelEl.hidden || phone.matches ? 0 : panelEl.offsetWidth });
panel.on('close', () => { panelEl.hidden = true; frameView(); $('scene').focus(); });
const show = () => { panelEl.hidden = false; frameView(); };
addEventListener('resize', frameView);

scene.on('pick', ({ type, id }) => {
  if (type === 'ship') {
    show();
    panel.openShip(id, director.describe(id)?.op);
    scene.focus({ ship: id });
  } else if (type === 'op') {
    show();
    panel.openOperation(id);
    scene.focus({ op: id });
  } else if (type === 'board') {
    const op = activeOps().find(o => store.state.tasks?.get(o.id)?.length);
    if (op) { show(); panel.openOperation(op.id); }
  }
});
scene.on('hover', hit => { $('scene').style.cursor = hit && hit.type !== 'floor' ? 'pointer' : ''; });

const daylight = () => { const h = new Date().getHours(); scene.setNight(h < 7 || h >= 20); };
daylight();
setInterval(() => { daylight(); usage(); }, 60_000);

director.start();
try {
  await store.start();
} catch (e) {
  fail('Cannot reach Admiralty. Reload to try again.', e);
}
