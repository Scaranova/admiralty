// Getting around the headquarters: the walkable grid, A*, and who has which seat. No three.js: tested with node.

const SQRT2 = Math.SQRT2;
export const yawTo = (from, to) => Math.atan2(to.x - from.x, to.z - from.z);

/** Walkable cells of a layout: inside the building, a shoulder's width from walls and furniture, reachable from the door. */
export function createGrid({ bounds, inside, blocks, door }, { cell = 0.25, radius = 0.2 } = {}) {
  const cols = Math.ceil((bounds.x1 - bounds.x0) / cell), rows = Math.ceil((bounds.z1 - bounds.z0) / cell);
  const free = new Uint8Array(cols * rows);
  const cx = i => bounds.x0 + (i + 0.5) * cell, cz = j => bounds.z0 + (j + 0.5) * cell;
  const col = x => Math.floor((x - bounds.x0) / cell), row = z => Math.floor((z - bounds.z0) / cell);
  const fill = ({ x0, z0, x1, z1 }, value) => {
    for (let j = Math.max(0, row(z0)); j <= Math.min(rows - 1, row(z1)); j++)
      for (let i = Math.max(0, col(x0)); i <= Math.min(cols - 1, col(x1)); i++)
        if (cx(i) > x0 && cx(i) < x1 && cz(j) > z0 && cz(j) < z1) free[j * cols + i] = value;
  };
  for (const r of inside) fill(r, 1);
  for (const [x0, z0, x1, z1] of blocks) fill({ x0: x0 - radius, z0: z0 - radius, x1: x1 + radius, z1: z1 + radius }, 0);

  const STEPS = [[1, 0, 1], [-1, 0, 1], [0, 1, 1], [0, -1, 1], [1, 1, SQRT2], [1, -1, SQRT2], [-1, 1, SQRT2], [-1, -1, SQRT2]];
  const open = (i, j) => i >= 0 && j >= 0 && i < cols && j < rows && free[j * cols + i] === 1;
  /** Calls fn(cell, cost) for each neighbour; a diagonal never cuts a corner. */
  const around = (at, fn) => {
    const i = at % cols, j = (at - i) / cols;
    for (const [di, dj, cost] of STEPS)
      if (open(i + di, j + dj) && (!di || !dj || (open(i + di, j) && open(i, j + dj)))) fn(at + di + dj * cols, cost);
  };

  // Keep only what the door leads to: a pocket closed in by furniture is no place to send anyone.
  const reached = new Uint8Array(cols * rows), queue = [];
  const first = nearestCell(door);
  if (first >= 0) { reached[first] = 1; queue.push(first); }
  while (queue.length) around(queue.pop(), n => { if (!reached[n]) { reached[n] = 1; queue.push(n); } });
  for (let k = 0; k < free.length; k++) free[k] &= reached[k];

  function nearestCell(p) {
    const i0 = Math.min(cols - 1, Math.max(0, col(p.x))), j0 = Math.min(rows - 1, Math.max(0, row(p.z)));
    let best = -1, bestD = Infinity;
    for (let r = 0; r < Math.max(cols, rows); r++) {
      // Rings grow outward; a few more after the first hit settle which cell is truly nearest.
      if (best >= 0 && (r - 1) * cell > bestD) break;
      for (let j = j0 - r; j <= j0 + r; j++) for (let i = i0 - r; i <= i0 + r; i++) {
        if (Math.max(Math.abs(i - i0), Math.abs(j - j0)) !== r || !open(i, j)) continue;
        const d = Math.hypot(cx(i) - p.x, cz(j) - p.z);
        if (d < bestD) { bestD = d; best = j * cols + i; }
      }
    }
    return best;
  }
  const centre = at => ({ x: cx(at % cols), z: cz(Math.floor(at / cols)) });
  const isFree = p => open(col(p.x), row(p.z));

  /** Can she walk straight from a to b? Sampled finer than a cell. */
  function clear(a, b) {
    const n = Math.max(1, Math.ceil(Math.hypot(b.x - a.x, b.z - a.z) / (cell / 4)));
    for (let k = 0; k <= n; k++) if (!isFree({ x: a.x + (b.x - a.x) * k / n, z: a.z + (b.z - a.z) * k / n })) return false;
    return true;
  }

  const cost = new Float32Array(cols * rows), prev = new Int32Array(cols * rows);
  /** Way from `from` to `to`, as points, `from` left out. A place tucked in furniture is entered from the nearest free cell. */
  function path(from, to) {
    const start = nearestCell(from), goal = nearestCell(to);
    if (start < 0 || goal < 0) return [];
    const gi = goal % cols, gj = Math.floor(goal / cols);
    const guess = at => {
      const di = Math.abs(at % cols - gi), dj = Math.abs(Math.floor(at / cols) - gj);
      return Math.max(di, dj) + (SQRT2 - 1) * Math.min(di, dj);
    };
    cost.fill(Infinity); prev.fill(-1);
    cost[start] = 0;
    const heap = createHeap(), done = new Uint8Array(cols * rows);
    heap.push(start, guess(start));
    while (heap.size()) {
      const at = heap.pop();
      if (at === goal) break;
      if (done[at]) continue;
      done[at] = 1;
      around(at, (n, step) => {
        const c = cost[at] + step;
        if (c < cost[n] - 1e-4) { cost[n] = c; prev[n] = at; heap.push(n, c + guess(n)); }
      });
    }
    if (start !== goal && prev[goal] < 0) return [];
    const cells = [];
    for (let at = goal; at >= 0; at = prev[at]) cells.push(centre(at));
    cells.reverse();
    if (isFree(from)) cells[0] = { x: from.x, z: from.z };
    if (isFree(to)) { if (cells.length > 1) cells[cells.length - 1] = { x: to.x, z: to.z }; else cells.push({ x: to.x, z: to.z }); }
    // Pull the string tight: skip every point she can walk straight past.
    const out = [cells[0]];
    for (let k = 0; k < cells.length - 1;) {
      let far = k + 1;
      for (let m = cells.length - 1; m > k + 1; m--) if (clear(cells[k], cells[m])) { far = m; break; }
      out.push(cells[far]);
      k = far;
    }
    const last = out[out.length - 1];
    if (Math.hypot(last.x - to.x, last.z - to.z) > 1e-6) out.push({ x: to.x, z: to.z });
    if (Math.hypot(out[0].x - from.x, out[0].z - from.z) < 1e-6) out.shift();
    return out;
  }
  return { cell, cols, rows, isFree, clear, path, nearest: p => { const at = nearestCell(p); return at < 0 ? null : centre(at); } };
}

function createHeap() {
  const keys = [], ranks = [];
  const swap = (a, b) => { [keys[a], keys[b]] = [keys[b], keys[a]]; [ranks[a], ranks[b]] = [ranks[b], ranks[a]]; };
  return {
    size: () => keys.length,
    push(key, rank) {
      let i = keys.push(key) - 1;
      ranks.push(rank);
      while (i > 0) { const up = (i - 1) >> 1; if (ranks[up] <= ranks[i]) break; swap(i, up); i = up; }
    },
    pop() {
      const top = keys[0], key = keys.pop(), rank = ranks.pop();
      if (keys.length) {
        keys[0] = key; ranks[0] = rank;
        for (let i = 0; ;) {
          let low = i;
          for (const c of [2 * i + 1, 2 * i + 2]) if (c < keys.length && ranks[c] < ranks[low]) low = c;
          if (low === i) break;
          swap(i, low); i = low;
        }
      }
      return top;
    },
  };
}

/**
 * Who has which place. A ship holds one place at a time, two ships never share one; her desk stays hers.
 * claim() returns {key, x, z, yaw, sit}: where she stands, and where she sits when the place has a chair (`sit` or null).
 */
export function createSeating(layout, grid) {
  const held = new Map(), desks = new Map(), slots = new Map();
  const GAP = 0.6;

  /** Keeps each operation at its table; gives newcomers the first free one. False when the hall is too small. */
  function setOperations(ids) {
    for (const id of [...slots.keys()]) if (!ids.includes(id)) slots.delete(id);
    const used = new Set(slots.values());
    for (const id of ids) {
      if (slots.has(id)) continue;
      const table = layout.tables.find(t => !used.has(t.slot));
      if (!table) return false;
      used.add(table.slot);
      slots.set(id, table.slot);
    }
    return true;
  }
  function setLayout(nextLayout, nextGrid) { layout = nextLayout; grid = nextGrid; }
  /** One desk each, in fleet order; newcomers take the first one free. */
  function setShips(ids) {
    for (const id of [...desks.keys()]) if (!ids.includes(id)) { desks.delete(id); held.delete(id); }
    for (const id of ids) if (!desks.has(id)) {
      const used = new Set(desks.values());
      let n = 0;
      while (used.has(n)) n++;
      desks.set(id, n);
    }
  }

  const crowded = (id, p) => [...held].some(([other, h]) => other !== id && Math.hypot(h.x - p.x, h.z - p.z) < GAP);
  const spot = (key, s, group) => ({ key, group, x: s.x, z: s.z, yaw: s.yaw, sit: s.sit || null });
  function take(id, group, list) {
    const now = held.get(id);
    if (now?.group === group) return now;                  // already there: she keeps her seat
    const taken = new Set([...held].filter(([other]) => other !== id).map(([, h]) => h.key));
    const i = list.findIndex((s, k) => !taken.has(`${group}#${k}`) && !crowded(id, s));
    return i < 0 ? null : spot(`${group}#${i}`, list[i], group);
  }
  /** Any free seat but the one she has: a stroll goes somewhere else each time. */
  function wander(id, group, list) {
    const now = held.get(id)?.key, taken = new Set([...held.values()].map(h => h.key));
    const free = list.map((s, k) => spot(`${group}#${k}`, s, group)).filter(s => s.key !== now && !taken.has(s.key) && !crowded(id, s));
    return free[Math.floor(Math.random() * free.length)] || null;
  }
  /** No seat left: a free place on the floor, as near as possible to `p`, turned towards it. */
  function beside(id, p, group, from = 0.85) {
    for (let r = from; r < 9; r += 0.35) {
      const n = Math.max(8, Math.round(r * 9));
      for (let k = 0; k < n; k++) {
        // In front first (towards the default camera), then alternately either side.
        const a = Math.PI / 4 + (k % 2 ? 1 : -1) * Math.ceil(k / 2) * 2 * Math.PI / n;
        const q = { x: p.x + Math.sin(a) * r, z: p.z + Math.cos(a) * r };
        if (grid.isFree(q) && !crowded(id, q)) return { key: `${group}@${id}`, group, x: q.x, z: q.z, yaw: yawTo(q, p), sit: null };
      }
    }
    const q = grid.nearest(p);
    return { key: `${group}@${id}`, group, x: q.x, z: q.z, yaw: 0, sit: null };
  }

  /** `place` as in scene.moveTo; for {ship}, `near` is where that ship is, or is going. Null for a place that does not exist. */
  function claim(id, place, near = null) {
    let got = null;
    if (place.ship != null) {
      if (!near || place.ship === id) return null;
      held.delete(id);
      got = beside(id, near, `ship:${place.ship}`);
    } else if (place.op != null) {
      const table = layout.tables[slots.get(place.op)];
      if (!table) return null;
      const group = `op:${place.op}`;
      got = take(id, group, table.seats) || beside(id, table, group, 2);
    } else if (place.room === 'desk') {
      const n = desks.get(id), own = layout.seats.desk[n];
      if (n == null) return null;
      got = own ? spot(`desk#${n}`, own, 'desk') : (held.get(id)?.group === 'desk' ? held.get(id) : beside(id, layout.rooms.desk, 'desk'));
    } else {
      if (!Object.hasOwn(layout.seats, place.room)) return null;
      const list = layout.seats[place.room];
      got = (place.stroll ? wander : take)(id, place.room, list) || beside(id, layout.rooms[place.room] || layout[place.room], place.room);
    }
    held.set(id, got);
    return got;
  }
  return { claim, release: id => held.delete(id), at: id => held.get(id) || null, setShips, setOperations, setLayout,
    desk: id => desks.get(id), slot: id => slots.get(id) };
}
