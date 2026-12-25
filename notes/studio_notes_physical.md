# Studio notes

Observations of the canvas, the paint and the tools at this easel, by
operation: what was done, what the paint did and, where it's known, why.
Each was seen under particular conditions and may be incomplete or wrong.
They describe how the easel behaves. Widths and positions are in canvas
units (the canvas is 1000 units wide).

## The canvas and ground

1. The linen's vertical threads are more even than the horizontal ones,
   which carry thick slubs a few millimeters long; their spacing follows the
   counts set in `canvas{}`.
2. The ground chosen in `canvas{}` shows through thin paint; body color
   hides it.
3. Light paint laid at light pressure over a wet dark catches only the high
   points of a knife-textured ground. The dark stays in the hollows as a
   net of fine dark lines that looks like cracking.
4. Bristles plow paint off the tops of the weave, so a thin first pass can keep
   small specks of bare ground. A second overlapping pass covers them.

## Paint in thin films

5. A coat of paint over paint of its own masstone looks the same at any
   thickness, so a mark from a pile matching what it lies on disappears
   into it.
6. A thin film looks different from its pile. Thin dark mixtures over
   a pale passage often come out lighter, warmer and more saturated than the
   masstone on the palette.
7. The thin fringe of a dark stroke over a light field can dry to a different
   hue from its body, depending on the pigment; some keep theirs.
8. Lead white hides strongly (its hiding in the guide's tube table is
   0.82; how much a coat covers also depends on its thickness). A thin veil
   of a pale lead-white mixture lies over what is under it and lightens it,
   like a scumble.

## Brushes and marks

9. Every brush is blunt unless given a `point`. A blunt brush's mark runs
   from about half its width at the lightest touch to its full width pressed
   (a little more with splay), so it can't taper to a point.
10. A pointed brush at light pressure lays a hairline, and its width grows
    with pressure. A band a few units wide needs real pressure or a blunt
    brush of that width. A stroke whose pressure falls off at the end draws
    down to the tip and still reaches the end of its path.
11. A brush keeps its paint across strokes. Each stroke lays most at its
    start, and the load runs down along the stroke, so a long drag with a
    wide brush runs dry partway and leaves thinly covered streaks and bands.
    Reload between long sweeps, or overlap from alternating ends.
12. A well-loaded hair wets the hollows of the weave. A nearly empty one
    skims the tops (dry brush, broken color). Soft hair bends down into the
    hollows; stiff bristle rides on the tops.
13. Whether a dry brush breaks up depends on its load, the pressure, the
    paint below and the ground's texture.
14. A pointed brush loaded below about a quarter stops wetting the hollows,
    and its thin line breaks up along the weave. Run dry, the tip loses its
    point and splits.
15. A pressed touch (`b:touch`) lays one continuous, nearly round patch (the
    paint bridges the hairs) that grows with pressure. A row of separate
    touches along a thin line reads as a string of beads; a short dragged
    stroke along it reads as one continuous ridge.
16. Parallel strokes that all start and stop at the same coordinates leave
    a visible seam or lobed band edge; stagger starts, ends and angles when
    covering a broad area.

## Wet into wet

17. A brush over open paint lifts some of it and mixes it with its own. A
    clean brush lifts wet paint, less as it sets, and nothing from set or
    dry paint.
18. Light touches into a wet dark dissolve into it. The same touches on
    paint that has set stay where they land.
19. A pale stroke dragged through a wet dark picks up the dark and comes out
    streaked, grayer and less opaque, so what is underneath shows.
20. A dark stroke laid into a wet pale passage lifts the pale and comes out
    paler than its pile.
21. A passage laid against a wet neighbor drags the neighbor into its edge.
22. Crossing strokes in wet paint thin each other at the crossings, and the
    layer below shows there.
23. A tacky surface grabs: a brush dragged over it leaves its paint sooner
    and in broken patches (stick and slip).

## Blending with a clean brush

24. A clean `badger` brush fuses open paint by lifting it and moving it. It
    can't move set or dry paint.
25. Because it carries wet paint along its stroke, wipe it often (`b:wipe(0.95)`)
    when working near a strong light-dark boundary so it doesn't drag one
    passage across another.
26. Repeated blending of one lean layer lifts paint off the tops of the
    weave, and the ground shows through as a pale lattice.
27. Blending spreads each thin spot in a layer into a soft-edged patch.

## Drying and time

28. Paint goes from open (workable) to setting, tacky and touch-dry.
    Drying depends on pigment, thickness and oil; the guide describes
    the times at this easel.
29. `wait` ages every point of the canvas at once. Which passages have set
    depends on their pigment, thickness and oil.
30. Long sequences of strokes age the paint in real hand-time slices as you
    work, so early strokes in a long sitting can begin to set while later
    ones are still open.

## Pencil

31. Graphite doesn't take on wet paint, and paint laid over it seals it.
    Thin paint lets a line show and body color hides it. Under a thin first
    layer a firm line reads as a thin dark line until a fuller layer covers
    it.
