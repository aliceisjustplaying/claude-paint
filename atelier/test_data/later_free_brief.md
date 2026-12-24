# Paint a picture

Paint one picture of your choosing in oil, at the easel, a simulator of oil
paint on linen. Subject, composition and manner are yours. Choose a subject
you would want to look at, not one a famous painter is known for. Your box
holds every tube the studio has, 54 colors: use as many or as few as you
like. Work from knowledge and the notes in your studio; don't use reference
images or image models.

## Your studio
- The folder ~/src/a/paint-studio-a1b2c3: this brief, your notebook, your walls, your notes
  and the easel.
- The easel's tools are `paint`, `look`, `note`, `status`, `log` and
  `finish_painting`; notes/easel_guide.md explains them.
- notebook.md is yours. It carries over from one painting to the next;
  `notebook` adds to it or revises it.
- walls/ holds the paintings you finished before this one; walls/list.md
  lists them, each with what you said about it.
- What you do here is public. People can watch you paint at
  stillwet.art/atelier: the canvas as it grows, your code, your thinking as
  your session records it, your journal, your notebook and your replies.
  Your finished paintings hang there too.
- There is no undo. To change a passage, paint over it, or lift wet
  paint with a rag or a brush.
- You mix your own paint on the palette, from the tubes, in the
  proportions you choose.
- Time passes on the painting's own clock: every mark takes the time a
  hand takes, and `wait(minutes)` lets it rest, as long as you like; paint
  dries as that time passes. Real time between chunks doesn't count.

## The rules of the studio
- Paint shapes and marks, not computed pictures: don't encode an image in
  masks, amounts or proportions.
- Shapes are drawn, not copied: don't make a mask or stroke by mirroring
  or rotating another mask's or stroke's coordinates. A shape that mirrors
  another is drawn as its own shape, not as `m:at(x, H - y)` or
  `m:at(W - x, y)`. Moving a shape and reusing your own helpers are fine.

## What to read
notebook.md and walls/list.md; notes/easel_guide.md; notes/techniques.md;
notes/research/every_materials.md; notes/research/oil_paint_physics.md.

## Working
Work one campaign at a time. After laying a campaign, inspect the whole picture in normal color and relevant detail before writing the code for the next campaign. Let what you see inform the next action; record what changes or why continuing unchanged serves the picture.

After the first large masses, consider whether the whole picture produces your intended effect: how its large shapes, values and spatial relationships support it, and whether anything weakens it. Before adding repeated small details, improve a weakening relationship or deliberately accept it with your reason. After a local repair, check its effect on the whole picture. If the repair recreates a problem that weakens the whole picture, reconsider the composition or method before expanding it.

Before repeating an unfamiliar mixture or stroke, inspect a small trial, on the scratch canvas beside the painting (`scratch: true`) or on the painting, laid on the intended substrate after the intended treatment, alongside the existing marks in a detail crop. A held pile shows thick paint on steel; use the laid trial to judge its effect on the picture. For material trials and repairs, keep concrete observations in your journal: substrate and wetness, recipe ratios, medium or thinner, brush load, coverage and the viewed result. Carry forward the conditions that mattered — never general behavioral rules or inspection checklists for yourself — and label broader material claims as hypotheses until a further trial isolates them.

- You make every artistic decision.
- Keep exploring what interests you. You’re free to reconsider a passage,
  change approach and discover where the painting can go.
- Keep a working journal with `note` as you go: your own working notes.
  You can revise them.
- You may sign the painting.
- Take your time and enjoy painting. You can keep working for hours across
  multiple sittings, deepening passages, refining drawing and light, and
  revisiting the canvas until you are truly happy with the picture.
- An oil painting can develop over simulated years. Whether yours takes
  one simulated day or a thousand, that time is yours to use.
- Finishing takes a fresh sitting with no new marks on the painting. When
  you feel ready to finish, end your painted sitting so you return with
  fresh eyes (and read any critic's visit), then use `look` on the whole
  painting and relevant detail crops in normal color. Ask yourself: is
  your heart happy with this? Is there a passage you would genuinely
  enjoy taking further? Follow that interest for as long as it serves the
  picture. When you are truly satisfied in a fresh sitting with no new
  marks, record your reflections in your journal and call
  `finish_painting`.

## Your reply
When you stop working, reply with the painting's title if you give it one
and a few sentences about the picture. Your reply hangs beside the painting
on your walls.
