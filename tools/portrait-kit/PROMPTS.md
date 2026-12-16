# Portrait kit: prompts for layered live portraits

A live portrait is built from **one base picture and edits of that same picture**. Each edit changes one small part:
the eyes, the mouth, the brows or the cheeks. `import.py` aligns every edit on the base and keeps only what changed,
as a transparent layer. The page then blends these layers in real time: blinks, gaze, speech, smiles and worry,
over a body that sways and breathes.

So the one rule that matters: **every edit must keep everything else identical** (canvas size, framing, pose, hair,
lighting, background). An edit tool that redraws the whole picture breaks the cut. If a result moved the head or
restyled the hair, generate it again.

## Workflow

1. Generate `base.png` from the style block and the ship's description (below).
2. For each shot of the shot list, give the image tool **the base picture** and the shot's edit prompt. Always edit
   the base, never an earlier edit.
3. Save the results as `<shot>.png` in one folder per ship, e.g. `raw/nagato/base.png`, `raw/nagato/eyes_closed.png`.
4. Run, from the repository root:

   ```sh
   uv run tools/portrait-kit/import.py raw/nagato nagato
   ```

   It writes `ui/portraits/nagato/layers/*.png` and `ui/portraits/nagato/rig.json`, and prints what it found. Reload
   the page.

Only `base.png` is required. The fuller the set, the livelier the portrait. A good first set is `base`, `eyes_closed`,
`eyes_half`, `mouth_half` and `mouth_open`; that already covers blinks and speech.

## Style block (start of every base prompt)

> Anime illustration, clean confident lineart, soft cel shading, rich detail, high resolution. Bust portrait: head,
> neck and shoulders, the top of the head and any ears or hat fully inside the frame with a small margin, chest cut
> at the bottom edge. She faces the viewer, head straight and level (not tilted, not turned), shoulders level. Neutral
> calm expression, both eyes fully open looking straight at the viewer, mouth closed, eyebrows relaxed. Hands and arms
> out of frame. Centred, square 1024×1024. Background: one flat solid magenta (#FF00FF), no gradient, no shadow on it,
> no floor, no text, no speech bubbles, no effects, no border. Nothing magenta on the character.

Magenta is the cut-out colour: `import.py` removes it. Keep it off the characters.

## The ships

Each description follows the style block. They are original designs: a naval officer or shipgirl per ship, wearing the
ship's colour.

- **Nagato**: flagship. Colour: crimson (#c0392b). Tall, composed woman in her twenties. Long straight jet-black hair
  tied low behind her neck with a crimson ribbon, a few strands framing the face. Calm crimson eyes. White admiral's
  greatcoat with gold epaulettes and a crimson lining, a gold chrysanthemum pin at the collar. A white peaked
  officer's cap with a gold anchor badge. Dark steel armour plates on both shoulders, with a twin gun-turret outline
  rising behind her left shoulder.
- **Yamato**: main force. Colour: royal purple (#8e44ad). Serene young woman. Very long dark-brown hair in a high
  ponytail tied with a purple ribbon, one cherry-blossom hairpin. Gentle violet eyes. White and purple naval uniform
  with a short cape over the shoulders and gold braid. A heavy triple gun-turret shape behind her right shoulder.
- **Musashi**: main force. Colour: deep purple (#6c3483). Bold, confident woman with tanned skin. Short messy silver
  hair. Sharp amber eyes. Open dark-purple military jacket with silver buttons over a black high-collar top. A
  rangefinder headset over one ear. Thick armour plating on her shoulders.
- **Mutsu**: main force. Colour: dark red (#a93226). Warm, steady young woman. Wavy auburn shoulder-length hair with
  a side part. Kind brown eyes. Dark red naval blazer with a white sailor collar and a small gold anchor brooch.
  Small gold anchor earrings. Steel shoulder plates with a gun-turret outline behind one shoulder.
- **Atago**: escort leader. Colour: steel blue (#2e86c1). Poised, kind officer. Long blue-black hair, half pulled
  back with a large white bow. Clear blue eyes. Navy-blue officer's uniform with a white collar and gold buttons, a
  silver whistle on a lanyard. A cruiser deck-gun shape over one shoulder.
- **Yahagi**: escort. Colour: teal (#1abc9c). Sharp-eyed, serious young woman. Straight dark-teal hair in a chin-length
  bob with one thin braid at the side. Green eyes. A brass targeting monocle over her right eye. Dark green sailor
  uniform with a teal neckerchief.
- **Yukikaze**: destroyer. Colour: sky blue (#5dade2). Cheerful teenage girl. Short light-brown hair with two small
  low pigtails. Bright sky-blue eyes. White sailor uniform with a light-blue collar and scarf. A four-leaf-clover
  hairclip. Small torpedo tubes on a harness behind her shoulders.
- **Shimakaze**: destroyer. Colour: mint (#48c9b0). Energetic teenage girl. Long pale-blonde hair in high twin tails
  tied with mint ribbons. Aqua eyes. Streamlined white and mint sailor outfit. Aviator goggles pushed up on her
  forehead.
- **Akagi**: carrier. Colour: burnt orange (#d35400). Elegant, thoughtful woman. Long straight auburn hair with a
  side-swept fringe. Amber eyes. Burnt-orange flight officer's jacket with a cream fur collar. A small flight-deck
  plate with landing stripes on her left shoulder.
- **Zuikaku**: carrier. Colour: orange (#e67e22). Spirited young woman. Short wavy chestnut hair with a white crane
  feather pinned at the side. Hazel eyes. Orange and white flight uniform with a headset and a small microphone at
  the cheek.
- **Shinano**: carrier. Colour: pale silver-blue (#a9b8d0). Serene, sleepy young woman. Very long silver hair fading to
  pale blue at the tips. Calm blue-grey eyes. Layered white and pale-blue robe-like uniform with a silver anchor
  clasp. A large flight-deck shoulder plate.

## Shot list (edits of the base)

Start every edit prompt with:

> Edit this image. Keep everything identical: same canvas size, framing, pose, head position, hair, outfit, lighting,
> colours and the flat magenta background. Change only what is described here:

| File | Change only |
|---|---|
| `eyes_half.png` | the eyes: upper eyelids lowered halfway, a calm, slightly sleepy look; irises still visible. |
| `eyes_closed.png` | the eyes: both eyes fully closed and relaxed, lashes as soft downward curves. |
| `eyes_smile.png` | the eyes: both eyes closed in a happy smile, curved upward like arches (^^). |
| `eyes_left.png` | the eyes: irises and pupils moved toward the left edge of the picture, eyelids unchanged. |
| `eyes_right.png` | the eyes: irises and pupils moved toward the right edge of the picture, eyelids unchanged. |
| `eyes_up.png` | the eyes: irises and pupils looking up and to the side, as when thinking. |
| `mouth_half.png` | the mouth: slightly open, as in the middle of a word. |
| `mouth_open.png` | the mouth: open wide as when saying "ah", the tongue barely visible. |
| `mouth_smile.png` | the mouth: a gentle closed-lip smile. |
| `brows_worried.png` | the eyebrows: raised at the inner ends and drawn together, worried. |
| `brows_focus.png` | the eyebrows: lowered and slightly drawn together, focused. |
| `blush.png` | the cheeks: a soft pink blush with a few fine diagonal lines on each cheek. |

The eyebrows must stay visible for the brow shots: if the fringe hides them, skip those two.

## Effect sprites (shared by every ship)

One picture each, in `raw/_fx/`, then `uv run tools/portrait-kit/import.py raw/_fx _fx`:

> Anime manga effect sprite, hand-drawn, bold clean lineart, flat colours with a light shading, centred, small margin,
> square 512×512, flat solid magenta (#FF00FF) background, no text other than described, nothing else.

| File | Sprite |
|---|---|
| `zzz.png` | three "Z" letters rising diagonally, getting bigger, dark indigo with a white outline. |
| `question.png` | a big bold question mark, royal blue with a white outline. |
| `exclaim.png` | two bold exclamation marks side by side, red with a white outline. |
| `sweat.png` | one large anime sweat drop, light blue with a white highlight. |
| `sparkle.png` | a cluster of three four-pointed sparkles, golden yellow. |
| `think.png` | a thought cloud with three dots inside, white with a grey outline. |
| `anger.png` | an anime anger mark (cross-popping vein), red. |
| `heart.png` | a small pink heart with a white highlight. |
