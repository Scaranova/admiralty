# rig.json — a portrait's face, for live portraits

Optional, one per ship folder. Coordinates are pixels of the ship's pictures (all of one ship share framing).

```json
{"eyes":[{"x":235,"y":284,"rx":27,"ry":17,"a":-3},{"x":340,"y":279,"rx":27,"ry":17,"a":-3}],
 "mouth":{"x":293,"y":339,"w":16,"a":0},
 "neck":0.8, "headTop":0.1,
 "use":{"standby":"default"},
 "eyesIn":["default","thinking","working","waiting"],
 "openMouth":["waiting"]}
```

Portraits imported with `tools/portrait-kit/import.py` get a generated rig.json with a `layers` list: they blend
drawn expressions instead of painting eyelids. The fields below are for single pictures.

- `eyes`: centre, half-width, half-height and tilt (degrees) of each eye. The eyelid takes the skin colour found
  `skin` × `ry` below the eye (default 2.2) and the lash colour from the eye's top edge.
- `mouth`: where speech is drawn, its width and tilt.
- `neck` / `headTop`: rows (0 = top, 1 = bottom of the square crop) between which the head turns into the body.
- `use`: show another picture for a state (an open-eyed default for standby lets her blink and look around).
- `eyesIn`: the pictures whose eyes are open where `eyes` says (default: only `default`).
- `openMouth`: pictures whose mouth is already open: no speech drawn over them.
