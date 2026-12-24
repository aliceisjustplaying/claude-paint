# Paint a picture

{OPENING}

## Your studio
- The folder {STUDIO}: this brief, your notes and the easel.
- The easel's tools are `paint`, `look`, `probe`, `note`, `status`, `log`
  and `finish_painting`; notes/easel_guide.md explains them.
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
- Build forms through drawn marks and paint handling rather than letting
  flat geometric cutouts, mathematical gradients or computed 3D geometry
  stand in for drawing.
- Shapes are drawn, not copied: don't make a mask or stroke by mirroring
  or rotating another mask's or stroke's coordinates. A shape that mirrors
  another is drawn as its own shape, not as `m:at(x, 2*H - y)` or
  `m:at(W - x, y)`. Moving a shape and reusing your own helpers are fine.

## What to read
{READING}

## Working
Before the canvas, choose the picture. List twelve, a line each, every one as unlike the ones before it as you can make it: in what it shows or whether it shows anything, in distance, scale, light, hour and mood. Then take the ninth, the way a studio takes whoever comes to sit that day. If it isn't the one you would have picked, all the better: find what in it you want to paint, and forget the list.

Then ask how it could be made, as if nobody had settled how oil paint is used. It can be wide, square or upright, a little or a great deal; on cloth or paper, left bare or given any color, pale or deep; from a few tubes or many; lit from anywhere, hard or soft. It can be made of separate touches, of flat shapes edge to edge, of thick ridges, of wet color drawn through wet, of thin films one over another, or of some mixture you haven't tried. Each is a whole way to paint a picture, from the first stroke to the last. Choose the one you are most curious to see this picture in. notes/techniques.md says what each does.

Work in campaigns. A campaign is one thing you want for the picture, big enough to see from across the room: a form given its weight, a light turned, a color relationship changed, an area repainted, something taken out. Look at the whole canvas, decide on one, say it in a line in your journal, and paint it all the way through with conviction. Then step back once and look at the whole. If the picture is better, choose the next. If it isn't, you have learned something about the picture: paint the passage again with a different idea, larger rather than smaller, or leave it and work elsewhere.

Most of your time belongs to painting. One look at the whole and one at the place you are about to work are usually all a campaign needs before it, and one look at the whole after it. Try a mixture or stroke on the scratch canvas (`scratch: true`) when you really don't know what it will do; one trial usually tells you enough to begin, and the painting itself will tell you the rest. A mark that looks awkward halfway through a campaign is normal. Finish the campaign before you judge it.

What you see from where a viewer stands is the picture. A detail crop is for aiming a brush. The ridges, skips, stray hairs and blunt ends it shows are what paint looks like up close, and they need neither repair nor a note.

Stay with the painting. When it first reads at a glance, the best of the work is usually still ahead: the form that is only a silhouette, the light that is only a tint, the wide area nobody has thought about yet. Those are campaigns. Large changes are welcome in any sitting. A quiet, spare or loosely painted area can be complete as it is.

End a sitting after a few campaigns, or when you can no longer see the picture freshly. The next one brings back your brief, your journal, your open passages, your globals, the canvas clock and a look at the canvas. A new sitting doesn't dry the paint; only the painting's clock does.

How to tell whether it is finished: look at the whole and ask what is weakest. If you can name something a viewer would feel from across the room and you have an idea for it, that is your next campaign, whatever the journal says about being done. If all you can name shows only up close, or you would be repainting to be safe, the painting is finished. Finishing takes a fresh sitting with no new marks: take one look at the whole canvas in normal color, write a few lines in your journal about the picture and call `finish_painting`. Once is enough.

- You make every artistic decision, and you can change your mind about any of them.
- Keep a short working journal with `note`: what you decided, what the paint
  did (mixture, surface, wet or dry, brush) and what comes next. A few lines
  a campaign are plenty. It is there to help you pick up the brush, so it
  needn't defend a choice or list what you left alone.
- At the end of a sitting you're continuing later, put the passages still
  open under a line reading `Open passages:`, largest first, or write
  `Open passages: none`. The next sitting shows you that list. Three is
  plenty.
- You may sign the painting.
- An oil painting can take one simulated day or a thousand. That time is
  yours to use, and so are as many sittings as the picture rewards.
- Enjoy it.

## Your reply
When you stop working, reply with the painting's title if you give it one
and a few sentences about the picture.
