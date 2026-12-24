// The headquarters on paper: rooms, walls, furniture and seats. Pure data, no three.js, so node can test it.
// Metres; x grows east, z grows south. Yaw 0 faces +Z (south), a quarter turn faces +X (east).

export const WALL = { tall: 3.1, low: 0.32, partition: 0.95, thick: 0.2 };
const WEST = -17, EAST = 17, NORTH = -12, SOUTH = 12;
const HALL_Z = -4;                                   // south edge of the command room and the meeting hall
const TABLE = { x0: -2.8, pitch: 4.4, rows: [-6, -10], base: 5 };
const { PI, sin, cos, ceil, max } = Math;

/** Meeting tables the hall holds with its base columns; more operations lengthen it eastward. */
export const BASE_SLOTS = TABLE.base * TABLE.rows.length;
export const columnsFor = slots => max(TABLE.base, ceil(slots / TABLE.rows.length));

// Footprint (width along x, depth along z) of each furniture type, before rotation. No entry: nothing to walk around.
const FOOT = {
  desk: [1.6, 0.75], chair: [0.5, 0.5], reviewTable: [3.6, 1.1], counter: [4.4, 0.7], chartTable: [3.4, 1.9],
  console: [0.8, 1.5], board: [5.8, 0.35], meetingTable: [1.7, 1.7], shelf: [3.6, 0.55], sofa: [2.3, 0.9], armchair: [0.9, 0.9],
  coffeeTable: [1.3, 0.8], bar: [3.2, 0.7], plant: [0.55, 0.55], workbench: [2.6, 0.8], hull: [1.9, 3.6], drum: [0.6, 0.6],
  crate: [0.9, 0.9], cabinet: [1.2, 0.5], bell: [0.5, 0.5], globe: [0.7, 0.7], flag: [0.4, 0.4],
};

/** Seats: where she stands, and for a seat with a chair (`sit`), where she sits. */
const seat = (x, z, yaw, sit = null) => ({ x, z, yaw, sit });

export function buildLayout(slots = 0) {
  const columns = columnsFor(slots);
  const hallEast = EAST + (columns - TABLE.base) * TABLE.pitch;
  const furniture = [], seats = {}, blocks = [];
  const put = (type, x, z, turn = 0, extra = {}) => {
    furniture.push({ type, x, z, turn, ...extra });
    const foot = FOOT[type];
    if (!foot) return;
    const [w, d] = turn % 2 ? [foot[1], foot[0]] : foot;
    blocks.push([x - w / 2, z - d / 2, x + w / 2, z + d / 2]);
  };

  // --- desks: three rows of five, everyone facing south, so the default view sees faces
  seats.desk = [];
  for (let row = 0; row < 3; row++) for (let col = 0; col < 5; col++) {
    const x = -15.3 + col * 2.6, z = 1.7 + row * 3.6;
    put('desk', x, z, 0, { index: seats.desk.length });
    put('chair', x, z - 0.72);
    seats.desk.push(seat(x + 0.68, z - 0.78, 0, { x, z: z - 0.62, yaw: 0 }));
  }
  put('plant', -16.5, -1.5); put('plant', -4.1, 11.4); put('cabinet', -9, 11.6, 0);

  // --- command room: the wall order board, the chart table, the radio consoles
  put('board', -11, -11.55); put('chartTable', -11, -7.4);
  for (const z of [-10, -8, -6]) put('console', -16.4, z);
  put('flag', -16.4, -11.4); put('flag', -5.8, -11.4); put('globe', -6, -5); put('plant', -16.4, -4.6);
  seats.command = [seat(-12.2, -8.8, 0), seat(-11, -8.8, 0), seat(-9.8, -8.8, 0), seat(-8.8, -7.4, -PI / 2),
    seat(-13.2, -7.4, PI / 2), seat(-10, -6, PI), seat(-12, -6, PI)];

  // --- review desk
  put('reviewTable', 0.75, 0.6);
  seats.review = [];
  for (const dx of [-1.15, 0, 1.15]) {
    put('chair', 0.75 + dx, -0.32);
    seats.review.push(seat(0.75 + dx + 0.55, -0.4, 0, { x: 0.75 + dx, z: -0.22, yaw: 0 }));
  }
  put('cabinet', -2.7, 2.1); put('plant', 2.7, 2.1);

  // --- front desk: she who needs the Admiral stands on the rug, before the counter
  put('counter', 0.75, 5.6); put('bell', -2.8, 11.3); put('plant', 4.4, 11.4); put('plant', -2.9, 3.2);
  seats.front = [];
  for (const [dx, z] of [[0, 9.4], [-1.8, 9.4], [1.8, 9.4], [-0.9, 7.8], [0.9, 7.8], [-2.6, 7.8], [2.6, 7.8]]) seats.front.push(seat(0.75 + dx, z, 0));

  // --- archive
  for (const z of [-1.2, 0.7, 2.6]) put('shelf', 8.1, z);
  seats.archive = [seat(7.2, -0.25, PI), seat(8.6, 1.65, PI), seat(7.2, 3.5, PI), seat(9, -0.25, PI), seat(7, 1.65, PI)];

  // --- workshop, open on the slipway
  put('hull', 13.8, 1.3, 1); put('workbench', 13, 3.9, 0); put('crate', 11.4, 3.7); put('drum', 16.3, -1.4); put('drum', 15.6, -1.5);
  seats.dock = [];
  for (const x of [13.8, 12.6, 15]) seats.dock.push(seat(x, -0.35, 0), seat(x, 2.9, PI));

  // --- lounge
  seats.lounge = [];
  const couch = (x, z, turn, places) => {
    const yaw = turn * PI / 2, along = [cos(yaw), -sin(yaw)], out = [sin(yaw), cos(yaw)];
    put(places > 1 ? 'sofa' : 'armchair', x, z, turn);
    for (let i = 0; i < places; i++) {
      const k = (i - (places - 1) / 2) * 1.0;
      const px = x + along[0] * k, pz = z + along[1] * k;
      seats.lounge.push(seat(px + out[0] * 0.78, pz + out[1] * 0.78, yaw, { x: px + out[0] * 0.08, z: pz + out[1] * 0.08, yaw }));
    }
  };
  couch(8, 6.1, 0, 2); couch(6, 8.4, 1, 2); couch(10, 8.4, 3, 2);
  put('coffeeTable', 8, 8.4);
  couch(12.9, 8.2, 1, 1); couch(16.3, 8.2, 3, 1); couch(14.6, 6.2, 0, 1);
  put('coffeeTable', 14.6, 8.2, 1);
  put('bar', 14.6, 11.4); put('plant', 5.6, 11.4); put('plant', 16.4, 5.1); put('plant', 11.6, 5.1);
  seats.lounge.push(seat(13.6, 10.55, 0), seat(14.6, 10.55, 0), seat(15.6, 10.55, 0), seat(8, 10.4, PI), seat(9.4, 10.9, PI));
  // Handed out sofa by sofa, so that the first to rest do not crowd one of them.
  seats.lounge = [0, 4, 6, 9, 2, 7, 13, 8, 1, 11, 5, 3, 10, 12].map(i => seats.lounge[i]);

  // --- corridor: standing places along the wall, clear of the doorways, for those who stroll
  seats.corridor = [-15, -8.6, -6.2, 0, 2, 4, 8.6, 10.6].map(x => seat(x, -3.4, 0));

  // --- meeting hall: one round table per operation slot, five chairs, five standing places between them
  const tables = [];
  for (let c = 0; c < columns; c++) for (const z of TABLE.rows) {
    const x = TABLE.x0 + c * TABLE.pitch, places = [];
    for (let i = 0; i < 5; i++) {
      const a = (i / 5) * 2 * PI + PI / 5, b = a + PI / 5;
      const at = (angle, r) => ({ x: x + sin(angle) * r, z: z + cos(angle) * r, yaw: angle + PI });
      const s = at(b, 1.4), chair = at(a, 1.2);
      places.push(seat(s.x, s.z, s.yaw, chair));
    }
    put('meetingTable', x, z);
    tables.push({ slot: tables.length, x, z, seats: places });
  }

  // --- walls. Outer ones carry their outward side: the scene lowers those between the camera and the rooms.
  const outer = [], partitions = [];
  const wall = (x0, z0, x1, z1, nx, nz, holes = []) => outer.push({ x0, z0, x1, z1, nx, nz, holes });
  wall(WEST, NORTH, hallEast, NORTH, 0, -1);
  wall(WEST, SOUTH, EAST, SOUTH, 0, 1, [{ from: -0.45, to: 1.95 }]);          // front door
  wall(WEST, NORTH, WEST, SOUTH, -1, 0);
  if (hallEast > EAST) {
    wall(EAST, HALL_Z, hallEast, HALL_Z, 0, 1);
    wall(hallEast, NORTH, hallEast, HALL_Z, 1, 0);
    wall(EAST, HALL_Z, EAST, SOUTH, 1, 0, [{ from: -0.4, to: 3 }]);
  } else wall(EAST, NORTH, EAST, SOUTH, 1, 0, [{ from: -0.4, to: 3 }]);       // slipway
  const part = (x0, z0, x1, z1) => partitions.push({ x0, z0, x1, z1 });
  part(WEST, HALL_Z, -12, HALL_Z); part(-10, HALL_Z, -4, HALL_Z);             // command and hall, onto the corridor
  part(-1.6, HALL_Z, 5, HALL_Z); part(7, HALL_Z, 12.4, HALL_Z); part(14.4, HALL_Z, EAST, HALL_Z);
  part(-5, NORTH, -5, -9); part(-5, -7.2, -5, HALL_Z);
  part(-3.5, -2, -3.5, 3.4); part(-3.5, 5.2, -3.5, SOUTH);                    // office | review and lobby
  part(-3.5, 2.6, 3.1, 2.6);                                                 // review | lobby
  part(5, -2, 5, 7.6); part(5, 9.4, 5, SOUTH);                                // lobby | lounge
  part(5, 4.5, 6, 4.5); part(7.5, 4.5, EAST, 4.5);                            // archive, workshop | lounge
  part(10.7, -2, 10.7, 1); part(10.7, 2.4, 10.7, 4.5);                        // archive | workshop

  const half = WALL.thick / 2;
  for (const w of [...outer, ...partitions]) for (const [x0, z0, x1, z1] of solidParts(w))
    blocks.push([x0 - half, z0 - half, x1 + half, z1 + half]);

  const rooms = {
    desk: rect(WEST, -2, -3.5, SOUTH), command: rect(WEST, NORTH, -5, HALL_Z), meeting: rect(-5, NORTH, hallEast, HALL_Z),
    review: rect(-3.5, -2, 5, 2.6), front: rect(-3.5, 2.6, 5, SOUTH), archive: rect(5, -2, 10.7, 4.5),
    dock: rect(10.7, -2, EAST, 4.5), lounge: rect(5, 4.5, EAST, SOUTH),
  };
  return {
    bounds: rect(WEST, NORTH, hallEast, SOUTH), inside: [rect(WEST, NORTH, EAST, SOUTH), rect(EAST, NORTH, hallEast, HALL_Z)],
    door: { x: 0.75, z: 11.2, yaw: PI }, rooms, furniture, blocks, seats, tables, outer, partitions,
    corridor: rect(WEST, HALL_Z, EAST, -2),
  };
}

const rect = (x0, z0, x1, z1) => ({ x0, z0, x1, z1, x: (x0 + x1) / 2, z: (z0 + z1) / 2 });

/** The solid stretches of a wall, its openings (`holes`, measured along the wall's own axis) taken out. */
export function solidParts({ x0, z0, x1, z1, holes = [] }) {
  const alongX = z0 === z1, out = [];
  let at = alongX ? x0 : z0;
  const end = alongX ? x1 : z1;
  for (const h of [...holes, { from: end, to: end }]) {
    if (h.from > at) out.push(alongX ? [at, z0, h.from, z1] : [x0, at, x1, h.from]);
    at = h.to;
  }
  return out;
}
