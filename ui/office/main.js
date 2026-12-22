// Wiring only: store -> scene, director and HUD; scene picks -> panel.
import { createStore } from './store.js';
import { createScene } from './scene.js';
import { createDirector } from './director.js';
import { createPanel } from './panel.js';
import { createHud } from './hud.js';
import * as characters from './characters.js';

const $ = id => document.getElementById(id);
const fail = (what, e) => { console.error(what, e); $('hud-status').textContent = what; };

const store = createStore();
let scene;
try {
  scene = createScene($('scene'), { characters, reducedMotion: matchMedia('(prefers-reduced-motion: reduce)').matches });
} catch (e) {
  fail('The 3D view cannot start here (WebGL needed). The chat view still works.', e);
  throw e;
}

const activeOps = () => (store.state.operations || []).filter(o => o.kind === 'op' && o.status !== 'done');

function board() {
  scene.setBoard(activeOps().flatMap(o => store.state.tasks?.get(o.id) || []));
}

// Subscribed before the director: ships and tables exist when it moves them.
store.on('change', () => {
  scene.setShips(store.state.ships || []);
  scene.setOperations(activeOps());
  board();
  $('hud-status').textContent = '';
});
store.on('tasks', board);

const director = createDirector({ store, scene });

const panelEl = $('panel');
const panel = createPanel(panelEl);
// The scene centres on what the bar, the drawer and the panel leave free. On a phone the panel covers everything.
const phone = matchMedia('(max-width:640px)');
let hud;
const frameView = () => {
  const right = panelEl.hidden || phone.matches ? 0 : panelEl.offsetWidth;
  scene.setPaused(!panelEl.hidden && phone.matches);
  // The bar wraps beside the panel rather than going under it.
  $('hud').style.setProperty('--right', `${right}px`);
  const top = $('topbar').getBoundingClientRect().bottom;
  $('hud').style.setProperty('--under', `${top + 8}px`);
  scene.setInsets({
    top,
    right,
    ...hud?.insets(),
  });
};
panel.on('close', () => { panelEl.hidden = true; frameView(); });
const show = () => { panelEl.hidden = false; frameView(); };
addEventListener('resize', frameView);

function openShip(id, op = director.describe(id).op ?? undefined) {
  show();
  panel.openShip(id, op);
  scene.focus({ ship: id });
}
function openOp(id) {
  show();
  panel.openOperation(id);
  scene.focus({ op: id });
}

scene.on('pick', ({ type, id }) => {
  if (type === 'ship') openShip(id);
  else if (type === 'op') openOp(id);
  else if (type === 'board') hud.show('orders');
});
scene.on('hover', hit => { $('scene').style.cursor = hit && hit.type !== 'floor' ? 'pointer' : ''; });

director.start();
// After the director: the lists show what it has just decided.
// Between a phone and a wide screen the drawer and the conversation do not fit side by side.
const makeRoom = () => {
  if (panelEl.hidden || phone.matches || innerWidth - panelEl.offsetWidth >= 360) return;
  // Closing sends the focus to the scene; a keyboard user keeps their place outside the panel.
  const held = document.activeElement;
  panel.close();
  if (held && !panelEl.contains(held)) held.focus();
};
hud = createHud({ store, scene, director, openShip, openOp, layout: frameView, makeRoom });
frameView();
new ResizeObserver(frameView).observe($('topbar'));
try {
  await store.start();
} catch (e) {
  fail('Cannot reach Admiralty. Reload to try again.', e);
}
