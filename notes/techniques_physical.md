# Techniques at the easel

How the oil painter's techniques are done with this easel's physical tools,
and the traps that cost a painting time. `notes/easel_guide.md` says what
each tool does; this says how to use them. What you paint is yours to choose.

## Plan before you paint

- **Try it on the scratch canvas** (`scratch: true`): a mix, a stroke, a
  glaze, a wipe. Lay the underlayer it will go over, let it dry as long as
  it has on the painting, and compare the trial with the passage in a detail
  crop. Then paint it on the painting with the same pile and the same
  handling.
- **Test the plan the picture rests on.** `look` with `mode: "value,squint"`
  shows it as big masses of light and dark, useful when tone carries it. A
  picture that rests on hue, line, pattern or surface is better judged in
  the normal view.
- **Coordinates.** A look's pixels are not canvas units. Use `grid: true` (or
  a crop with `grid: 10`) to read positions off a look before aiming a
  stroke or knife pass at something you saw.

## When a passage won't come right

Most strokes need none of this: load the brush and paint. These help when
paint has behaved in a way you didn't expect.

1. **Check the paint state.** Use `drying(x, y)` along the next passage and
   at its edges: `"open"` blends and lifts; `"setting"` is stiff and barely
   blends; `"tacky"` has set and grabs the brush; `"dry"` is touch-dry.
   The call reads the top film. Where no wet paint lies, as in a gap
   between strokes, it reads the set layer beneath. A set layer under wet
   paint can still be tacky and grab the brush, so read a nearby gap too.
   Lay into open paint when you want strokes to fuse; wait for it to set
   when you want them separate. If tacky paint breaks the stroke, wait
   longer. See the guide's [Time](easel_guide.md#time).
2. **Diagnose a failed deposit in a detail crop.** Check the load, the
   paint the brush passed through and the layer beneath.
   - Gaps between marks: if the brush runs dry, use shorter strokes and
     reload more often. If gaps remain, use a wider brush, firmer pressure
     or a second overlapping pass.
   - A continuous thin film showing the undercolor: test less thinning,
     a fuller load (`lay=`) or a mixture with stronger hiding. Evidence for
     these fixes is limited, so compare them on the scratch canvas first.
   - A mixture changed by paint carried on the brush: wipe the brush clean
     (`b:wipe(0.95)`) or use a fresh brush. If open underpaint caused the
     pickup and you want separate color, wait for it to set. Check the pile
     itself before changing its recipe.
3. **Prepare a transition.** Mix a few in-between tones, lay them side by
   side and look. Blend while the paint is open with a clean badger brush,
   as [Blending](#blending) describes, and stop at the signs listed there.
   In dry paint, build the transition with new interlocking strokes.
4. **Choose a repair.** If further handling keeps mixing an unsuccessful
   wet deposit, scrape or lift it before restating it. The knife scrapes
   wet paint down to set paint; the rag lifts it and leaves a thin tint.
   Inspect what remains before repainting. See [The knife](#the-knife) and
   [The rag](#the-rag) for handling and limits.
5. **Test a doubtful change.** Use the scratch procedure in
   [Plan before you paint](#plan-before-you-paint), matching the underpaint
   and its drying state. To learn what one condition does, change only
   that one. To get a better passage, change as many as you like; the
   result then shows what worked together, not which change caused it, so
   record it that way. Carry the handling that worked over to the painting.
   Leave the passage alone if another pass has no clear benefit.

## Support and ground

What the paint lies on is the first color of the picture, and wherever paint
is thin, broken or missing it is also the last. Two things about it are
yours to settle, and neither follows from the other.

One is its color. It can be lighter than anything you will put on it, so that
every stroke darkens; deeper than anything on it, so that every stroke is a
light; or somewhere between, so that strokes go both ways. It can side with
the picture's colors or oppose them, lean warm, lean cool or lean nowhere, be
as strong as a tube allows or have no color at all. Under paint that covers
everything it is never seen, and then plain white does as well as any.

The other is its surface: a primed cloth, smooth or toothed; the cloth itself,
unprimed (`raw=`); a sheet of paper (`paper=`), which also takes pastel and
pencil. The guide's [canvas](easel_guide.md#the-canvas) section says how each
of them takes paint.

## Ways of working

What sets one way of working apart from another is what a stroke meets when
it lands. It can meet open paint, and fuse with it: the color goes down at its
full strength, and a passage is changed by working into it while it is
wet, or by taking it off. It can meet bare support, and stay as it was put:
an even shape with its own edge, a separate touch, a slab off the knife, a
stain the cloth shows through. It can meet paint that has set, and lie over
it, hiding it or letting it through.

Each of these can carry a whole picture from the first stroke to the last,
and each can take an afternoon or a year. None is a preparation for another.
A picture made in open paint has no underpainting to wait for and no closing
film; one made of shapes or touches side by side has nothing beneath them;
one made in films is made by waiting. They can also be mixed, on purpose.
Decide what your strokes will meet before you choose the canvas, because the
support, the first stroke and the drying all follow from it.

The sections on [broken color](#broken-color), [impasto](#impasto),
[the knife](#the-knife), [blending](#blending) and
[glazing](#glazing-and-scumbling) have the handling.

## The whole picture, every time

- **Step back after every campaign**, once, and ask whether the whole picture
  is better for it. A fix can remove a defect and lose what it sat in: an even
  patch where there was a turn, a quieter passage that has swallowed the form
  inside it, a cover that has cut across its neighbor.
- **Look from where a viewer stands.** `crop` and `survey` show the paint at
  full detail, which is useful for finding a hole or aiming a stroke. What
  shows only there is the paint's own surface.
- **Values and colors.** `mode: "value,squint"` shows whether the lights,
  middles and darks give the effect you want. A narrow range, a wide one, or
  one in which hue does the work of value can each be the point.
- **Edges and neighbors.** Overlap, color and edge handling separate shapes
  or join them. A uniform band or a firm boundary can serve the picture.
  Judge each against the whole.
- **Composition**: judge how the shapes work together for the effect you
  chose, in the format you chose. Where the emphasis sits, central,
  off-center or spread evenly, is yours to choose.

## Marks

- **Match the brush to the passage.** Use wide flats and filberts
  (`width=40..120`) for skies, grounds and broad planes, medium brushes for
  secondary masses, and pointed rounds or riggers for decisive accents. Avoid
  filling a broad region with dozens of tight parallel scanlines from a
  narrow brush: broad overlapping gestures cover cleanly and read as paint.
- **Range of marks.** `b:gesture` varies pressure through a turn, `b:stroke`
  drives clean bands or structural edges, `b:touch` lays discrete dabs and
  pointillist dots, and `k:lay` pulls crisp planes and broken ridges. A wide
  range of sizes gives some marks more weight than others; one size and shape
  over an area reads as texture or pattern.
- **Mark direction.** Direction can turn with a form, bind neighboring areas
  through a shared rhythm, or stay independent of what is depicted.
- **Pale passages.** Soft edges and little texture let a pale passage read as
  light; busy or outlined strokes make it read as an object or a surface.

## Spatter

- **Flicked paint makes scattered marks.**
  `b:spatter{at={x, y}, toward={dx, dy}}` throws droplets whose sizes,
  spacing and colors vary by themselves: aim the flick and let the droplets
  fall.
- **Thin the paint to make it fly**: a pile with medium or turpentine
  spatters; blotted paint hardly does. A hard flick gives a fine spray, a
  gentle one fat drops.
- **Aim the cone carefully** (`spread`, `toward`, `force`): droplets fly past
  neighboring edges just as on a real easel; lay spatter before fine
  foreground shapes, or overpaint what strays.
- A few flicks over a passage, then look.

## Form, shadow and space

- **A form can read as one mass** when its parts are related through color,
  value and overlap. Turn a form by stepping value and temperature across its
  planes rather than outlining it. A shape can also stay flat.
- **Shadows** take their color from the light that still reaches them and
  the surfaces nearby, so they differ from picture to picture and within one
  picture. Judge a shadow's value and temperature against what casts it and
  what surrounds it. Several neighboring piles laid in separate strokes vary
  it.
- **Space** can come from overlap, scale, placement, color, value or edges,
  and a picture can be deep, shallow or flat. Strong contrast and similar
  intensity throughout bring everything toward the surface; closer values
  and colors in one area set it apart from the rest.

## The palette

- **Look at the board before the canvas.** `look` with `palette: true` shows
  each heap thick and thinned over black: a mix that leans to an unexpected
  hue, one that stains or one that hides shows there, before they cost a
  passage.
- **Steer a mix on the board** with `p:add{...}` or `mix{{p1, a}, {p2, b}}`,
  and scrape heaps you are done with (`palette{scrape={...}}`) so the 16-heap
  board stays clean and ready.
- **Dirty board** (`palette{dirty=0.2..0.5}`) lets heaps drift gently toward
  each other through a sitting, harmonizing a picture; leave it at 0 when you
  want pure, clean chroma.

## Broken color

- **Many close piles.** Knife three to five piles of neighboring colors
  (warmer, cooler, lighter, darker) and lay them as separate strokes or
  `b:touch` dabs over the same area; the eye mixes them.
- **Two colors on one brush.** `b:load(p, 0.8); b:load(p2, 0.5, {side=1, share=0.4})`
  carries both colors side by side in one stroke, mingling as it goes.
  `streak=0.4` loads unevenly in bands of hairs.
- **Wet into wet.** A stroke dragged through wet paint picks some of it up
  and carries it along: color changes within the stroke. Work an area while
  it is open (`drying(x, y)` says "open") for soft transitions; wait for it
  to set for crisp, separate strokes on top.
- **White** raises opacity and lowers chroma. Check mixtures with a lot of it
  on the palette board before laying them.
- **Small corrections and accents** show most where their value differs from
  what surrounds them: a thin pale line on a dark can read as a crack.
- **The touch** can vary in brush, length, direction and pressure from passage
  to passage, or stay the same across the canvas as a pattern. Decide which
  the picture wants.

## Impasto

- **Film thickness.** Thick and thin paint side by side let raised ridges
  catch light by contrast. An even film, thick or thin, leaves the effect to
  color, value and edges. Vary brush `lay` and stroke pressure across a
  passage to build relief where the light strikes.
- Stiff paint holds the brush's marks: blot it (`pile{..., blot=0.3}`) or
  use it as it comes from the tube, with no medium. A full brush lays more
  with `lay=4` to `lay=16`; a coarse hog brush (larger `hair`) leaves coarser
  ridges.
- In stiff paint the hairs gather into clumps: strokes lie in ridges and
  furrows, walls rise along their sides, a bead where they end. Fluid paint
  levels flat, which suits a glaze.
- Check it with `look` and `mode: "relief"` (a low light at 25°, from
  any side you give with `light=`: it exaggerates relief) and with
  `mode: "gallery"` (55°, as the picture is seen on a wall). Judge the
  picture under the gallery light; use raking light to inspect the surface.
- Let impasto set before painting into it, unless you want the new stroke
  to drag the old one along.

## The knife

- `k = knife{width=30}; k:load(p, 1.0); k:lay(points, {pressure={0.5, 0.5}})`
  lays a slab with a flat top, torn where it parts from the blade (its ends,
  its leading edge): light pressure lays it thick, and the paint runs out
  sooner; firm pressure thin, and it goes further. The points set its path.
- Pulled lightly over **dry** impasto, it catches only the ridges: broken
  color over a textured underlayer, a sparkle of light paint on dark.
- `k:scrape(points, {pressure=1})` takes wet paint off down to what is dry:
  to restate a passage, or to leave a ghost of it.

## Blending

- **Blend with a clean soft brush.** Take a clean `badger` (`brush("badger", 35)`)
  or unloaded soft filbert and drag it lightly (`pressure={0.25, 0.35}`)
  along or across the seam between open wet passages. Wipe the brush often
  (`b:wipe(0.95)`) so you don't carry dark paint into lights or lights into
  darks.
- **Look after each pass.** A badger lifts paint as it moves it. When darks
  go pale, texture flattens or the weave shows through, stop. Over-blending
  turns live paint into plastic; leave honest brushwork wherever the eye
  will fuse it from across the room.
- **A seam that keeps coming back** needs another method. Lay an in-between
  tone across the transition, weave interlocking strokes of the two
  neighboring colors over set paint, or restate the whole passage boldly.

## Glazing and scumbling

These are optional tools for layered work. Many paintings use neither, and
either can come at any point where the paint beneath is dry.

- **Glaze**: a transparent paint with plenty of medium (`medium=0.7` to
  `0.85`, up to `0.95` for the strongest tubes) swept cleanly across a dry
  passage with a broad soft brush (`filbert`, `flat` or `badger`) at light,
  even pressure. It deepens and saturates and lets the light underneath
  through; it rescues a chalky passage. Over impasto it pools in the valleys
  and thins on the ridges, which then shine through. A strong tube lays a
  dark, nearly opaque film even with that much medium, and a pile that is
  mostly white lays a pale veil: try it small on the scratch canvas first.
- **Scumble**: light paint thinned with `thinner` (`0.4` to `0.7`) or loaded
  lightly on a nearly dry bristle brush, dragged across a dry darker passage
  so it breaks over the surface texture. Several light veils read more
  luminous than one heavy opaque pass. Try it on the scratch canvas first.
- Glazes and scumbles want the passage under them **dry** (`wait` until
  `drying` says so): over open paint they just mix.

## Keeping control

- **Order of work.** Paint large background masses first and cut foreground
  forms over them, or paint right up to a boundary and cut the edge back
  cleanly with the neighbor's color — just as oil painters carve a silhouette
  from both sides.
- **Clean edges without stencils.** Use a crisp `flat` brush (`orient="along"`
  or a fixed angle) or the edge of a `knife` to run a straight architectural
  edge, roof line or horizon. Let the background set (`wait`) if you need a
  sharp edge without picking up wet paint underneath.
- **Wipe before changing value.** A brush that just crossed a dark carries
  dark into the next pale stroke; `b:wipe(0.95)` or a separate brush for
  lights keeps values clean.
- **Save key coordinates in Lua globals** (horizon y, perspective vanishing
  points, landmark positions) so later chunks align naturally without
  re-measuring.
- **Small forms** drawn as a neat diagram of separate parts can read as
  icons; a few irregular touches or gestures can suggest the thing instead.
- **Taking paint off**: wet paint comes off with the rag (below) or the
  knife, down to the first set layer. Set paint stays: paint over it or
  glaze it. Either way it costs only painted time.

## The rag

- **It lifts wet paint down to the first set layer.** Earlier strokes that
  haven't set are part of the same wet film, so a firm lift can take them
  too, down to set paint or the ground. Before a wipe, check `drying(x, y)`
  in the paint: `"open"` paint lifts, `"setting"` paint comes away slowly,
  and `"tacky"` or `"dry"` paint has set and stays. A wipe usually leaves a
  thin wet tint, and `drying(x, y)` reads that tint as `"open"` or
  `"setting"`. If the tint is `"setting"`, or the set layer under it is still
  tacky, it grabs the brush when you repaint. Check it at a nearby gap in the
  paint, where `drying(x, y)` reads the set layer.
- **Dip it for a lift.** A dry rag lifts less and leaves a pale tint of
  the color in the weave: useful for wiping lights out of a wet film. To take
  a passage off, dip well (`r:dip(0.9)`), press firmly, wipe along overlapping
  paths, refold (`r:refold()`), and go over it again across the first
  direction with a fresh, dipped rag.
- **The spirits go in minutes.** Dampness halves every three minutes of
  painting time. Dip just before each wipe; `print(r.damp)` says how much is
  left.
- **A face fills up.** `print(r.load)`: near 1, the face lifts almost
  nothing, and the reply says so when a wipe ran on a full face. Call
  `r:refold()` between passes; when `r.soaked` nears 1 the whole cloth is
  full, so take a fresh rag.
- **Choose the pad width.** Along a crisp edge, use a rag narrower than the
  strip (`rag{width=15}`) so the pad lifts only what you aim at.
- **Expect a trace.** Even a good lift leaves a tint, streaks along the
  wipe or a rim where it stopped. Look at a detail crop before you call it
  clean, and before you paint over it. Thick paint takes many fresh, dipped
  wipes.
- **One lift, then a new plan.** If the same passage needs lifting twice,
  change what goes on it before painting it again.

## Time

- Time passes only as you paint or `wait`. Paint dries on its own clock:
  each tube at the rate in the guide's tube table, thin paint faster than
  thick. Added medium and the slower oils (walnut, poppy) slow it.
- **Check `drying(x, y)` at several points** along the next passage, its
  edges included: thick and thin parts of one passage dry at different rates.
- A painting can take an hour of painted time or many months. Over paint that
  has dried the next stroke sits on top; over open paint it mixes. Either can
  be what you want.

## Staying with it, and finishing

- A picture that reads at a glance has usually only begun to show what it
  could be. Coming back after a break, live with the whole for a while and
  follow what interests or bothers you: a weak color relationship, a dull
  shape, a surface that says nothing, a better idea. Changing it a great deal
  is as open to you as refining it.
- Depth of work isn't depth of paint. A picture in one skin of paint may have
  been reconsidered for weeks; one in many films may have been hurried.
  Open paint, flat shapes and bare canvas all reward long looking, and all of
  them can be taken further without being covered up.
- What tells you it is done is the whole canvas on a fresh look: nothing large
  is left that you would paint differently. Hours, layers and small blemishes
  don't come into it.

- This easel has no varnish: the picture keeps its matte and glossy passages as painted.
