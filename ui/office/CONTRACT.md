# Isometric office: interface contract

Plain ES modules, no bundler. Served by the existing static fallback at `/office/`.
Change a signature here only through the flagship. Everyone codes against it with stubs; nobody waits.

## Files and owners
| File | Owner |
|---|---|
| `ui/office/index.html` (import map, canvas `#scene`, `#hud`, `#panel`), `main.js` (wiring), `hud.js`, `office.css` | Yukikaze |
| `ui/office/vendor/` (three.module.js and its imports, GLTFLoader, OrbitControls if used, LICENSE, VERSION) | Yukikaze |
| `ui/office/scene.js`, `rooms.js`, `nav.js`, `layout.js` (rooms, walls, furniture and seats as plain data, no three.js) | Yamato |
| `ui/office/store.js`, `director.js`, `director.test.mjs` | Musashi |
| `ui/office/panel.js`, embed mode in `ui/index.html` | Mutsu |
| `ui/office/characters.js`, `models.js` | Shimakaze |

Import map: `three` -> `/office/vendor/three.module.js`, `three/addons/` -> `/office/vendor/addons/`.
Units: metres, Y up, floor at y=0. Characters face +Z, 1.7 to 2.1 m tall (the scene measures each one), origin between the feet.

## store.js (Musashi)
`createStore() -> store`; `store.start()` opens `/ws`, then loads `/api/snapshot`; it reloads on `operations`, `brief` and reconnection.
- `store.state`: `{ships, operations, states, usage, paused, tasks, messages}`. `states` is a Map keyed `"ship:op"` -> `{state, detail}`; `tasks` and `messages` are Maps keyed by op id.
- `store.on(kind, fn) -> off`: `change` (any reload), `connection` (an open connection was lost), and the raw websocket kinds `state`, `message`, `update`, `tasks`, `pins`, `usage`, `paused`, `shells`.
- `store.attention() -> [{id, op, ship, kind:'permission'|'question', text}]`: what truly awaits the Admiral. Listen to the kind `attention` for its changes.
- Beyond the above, `store.state` has `shells` (Map keyed `"ship:op"`), `connected` and `known` (false while the daemon is out of reach); `messages` holds only what arrived since the page opened.

`GET /api/attention` -> `[{id, op, ship, kind, text, at, request?}]`, oldest first; the websocket event `{kind:'attention'}` says to read it again.
`id` is the message's id in the chat, `at` its time in ms; `text` is the question, or the summary of the tool call. `request` (permissions only) is the number for `POST /api/permissions/{request}`.
A request to a supervisor is listed once it has waited ten minutes; the supervisor can still answer it, and the first answer wins; a question stays listed through a pause.

## director.js (Musashi)
`createDirector({store, scene}) -> {start(), stop(), describe(shipId) -> {activity, op, detail}}`.
Pure core, tested with node: `decide(ship, states, attention, recent, ships) -> {activity, op, target, detail}`; `target` is a place for `moveTo`, never null.

| Real state | activity | place |
|---|---|---|
| unknown: the daemon is out of reach | `unknown` | strolls, off work |
| no state, `docked`, or `error` in a closed operation | `off` | strolls |
| `standby` | `idle` | `lounge`, then strolls |
| `thinking` | `think` | own `desk` |
| `working` | `work` | own `desk` |
| `working`, detail starts `review:` | `review` | `review` |
| `standby` or `docked`, shells still running | `work` | own `desk` |
| present, with an entry in `attention()` for that operation, or `waiting` on the Admiral | `attention` | `front`, with marker |
| `waiting` on another ship (detail `asks @Name: ...`) | `wait` | beside that ship |
| `error` | `damaged` | `dock` |
| ship-to-ship message event | `talk`, a few seconds, then back | beside the recipient |

Beside a ship who is off duty: own `desk` instead.

Strolling is drawn only: no request, no ship started. Every few seconds one idle ship at rest walks to a free place in the
lounge, the corridor, the command room or the archive; none while `scene.isStill()`.

A ship in several operations shows one body: attention > error > working > thinking > waiting > standby > docked.
Never show an activity that no state or event supports.

## scene.js (Yamato)
`createScene(canvas, {characters, reducedMotion}) -> scene`
- `setShips(ships)`; `setOperations(ops)` (one table with a name board per active operation of kind `op`).
- `moveTo(shipId, place) -> Promise`, resolved on arrival or when superseded. `place`: `{room:'desk'|'review'|'front'|'lounge'|'dock'|'archive'|'command'|'corridor', stroll?}` (`stroll`, a number: any free seat but hers), `{op: id}` or `{ship: id}`. The scene allots seats; reduced motion teleports.
- `setActivity(shipId, activity)`, `setVisible(shipId, bool)`, `setMarker(shipId, null|'attention')`, `bubble(shipId, text, ms)`.
- `focus({ship}|{op}|{room})`, `rotate(steps)`, `zoom(factor)`, `pan(dx, dz)`, `setNight(bool)`, `setReducedMotion(bool)`.
- `setBoard(tasks)`: wall order board, `[{id, summary, assignee, status}]`.
- `on('pick', fn)`: `{type:'ship'|'op'|'board'|'floor', id?}`; `on('hover', fn)`: same.
- `isStill()`: walks are not shown (reduced motion, hidden page, covered scene).
- `stats() -> {fps, drawCalls, triangles}`, `dispose()`. No rendering while `document.hidden`.
- `setPaused(bool)`: same rules as a hidden page (walks end at once, no frames), for when the scene is wholly covered (the panel on a phone).
- `setInsets({left, right, top, bottom})`: pixels covered by panels on each side, omitted ones are 0; the view centres on what remains.
Text from ships is drawn on a canvas or set with `textContent`, never as HTML.

## characters.js, models.js (Shimakaze)
`createCharacter(ship) -> Promise<{object3d, setActivity(name), setWalking(bool), update(dt), dispose()}>`; `ship` is a snapshot ship.
Activities: `idle think work review attention wait damaged talk`. An unknown ship gets a design from her role and colour.
`models.js`: `loadCustom(name) -> Promise<gltf|null>`: tries `/models/<name>.glb`, name restricted to `[a-z0-9-]`; null when absent.
The server answers 204, not 404, for a missing `/models/*.glb`, so that an absent model is no console error.
`ui/models/` is gitignored. Characters are original work only: no asset or likeness from Azur Lane, The Sims or any other work; all adults, in uniform or workwear.

## panel.js (Mutsu)
`createPanel(el) -> {openShip(shipId, opId?), openOperation(opId), close(), isOpen(), on('close', fn)}`.
The panel is a same-origin iframe on the existing chat, `/?embed=1&op=<id>[&ship=<id>]`: sending, orders, pins, files and permissions
stay one implementation. Embed mode hides the sidebar; `ship` filters the log to her messages. Escape closes the panel.
The normal page without `embed` must not change, apart from a link to `/office/`.

## hud.js (Yukikaze)
`createHud({store, scene, director, openShip, openOp, layout, makeRoom}) -> {show(view), close(refocus?), insets()}`; `view` is `fleet`, `alerts` or `orders`.
- `openShip(id, op?)` and `openOp(id)` show the conversation and focus the scene; `layout()` tells the page that what covers the scene has changed; `makeRoom()` that the drawer has just opened, so that the page closes the conversation when the two do not fit side by side.
- `insets()`: the pixels the drawer takes, in the form `scene.setInsets` expects.

## Testing
Never use or restart the live server (127.0.0.1:7341) or its database. Run your own:
`ADMIRALTY_ADDR=127.0.0.1:<port> ADMIRALTY_DB=<own dir>/test.db ADMIRALTY_UI=$PWD/ui cargo run -- serve` with a port per ship:
Yamato 7401, Musashi 7402, Mutsu 7403, Shimakaze 7404, Yukikaze 7405, Akagi 7406, Atago 7407, Nagato 7408.
Do not order real ships from a test server: it spends the Admiral's tokens. Seed the test database or stub the store instead.
