# Engine 10: the pigment mixer, refitted

The default for new paintings. A log that names engine 9 or an older one paints as before, and its checkpoints keep their
bytes. Engine 10's latent is engine 9's with four more amounts, and its checkpoints carry its own mixer identity.

## What changed

1. **Smoother measured tables** (`calibrated10.bin`). Same Revigo data, model and split as engine 9. Raw spectra weigh
   0.3 instead of 0.05, the curvature penalty is 0.03 instead of 0.01, and the prior comes from the pure films alone.
   Engine 9's fit had a 550 nm spike in cobalt's absorption that canceled one in the whites' scattering. Mixed with a
   paint outside that fit the cancellation failed. The same dip-and-spike made bone black's thin films teal.
2. **Cadmium yellows** (`researched10.bin`: pale cadmium, cadmium yellow, deep cadmium). K/S and S profiles are LBNL's
   measured cadmium films, placed at each tube's own absorption edge from its chart spectrum. They were too weak in the
   blue and too absorbing in the green, so with cobalt they went through gray to purple. Their masstones are now the
   measured pigment's, brighter than the catalog color (deep cadmium #e8861e to #ffb700). Cadmium red keeps
   engine 9's table: the same method made it worse.
3. **Mars red** is LBNL's red oxide film. On Okumura's red oxide ladder (another maker's paint) it is 3.8 ΔE00 off, from
   5.0. Four more LBNL earths were tried under the same rule, set before scoring, and left out: raw sienna (8.0, from
   5.1) and raw umber (10.5, from 7.8) got worse, burnt sienna (4.7, from 4.7) and Mars yellow (1.3, from 1.3) did not
   improve. The other 23 researched tubes are engine 9's.
4. **Four tubes measured at last** (`tints10.bin`), which engine 9 knew only by color:
   - *Barium, strontium and zinc yellow* have the color and tinting strength Otero et al. measured (92, 78 and 65 % of
     lead chromate). Engine 10's color rule alone gave 9, 12 and 17 %: a color cannot show how strongly a paint absorbs
     violet. The wavelength of each edge was not fitted; it comes out at 451, 461 and 521 nm against 450, 483 and 510
     measured. Their pure colors are 0.3, 1.8 and 2.0 ΔE00 from the measured ones; barium and strontium yellow are
     greener than the catalog's colors because the measured pigments are (a* −7.7 and −11.4). Their scattering is the rule's, not measured; twice as much would make zinc yellow's tints about
     6 ΔE00 stronger still.
   - *Indian yellow* is solved from Golden's oil films of the genuine 19th-century pigment: two thicknesses and three
     titanium white tints. Each tint, left out in turn, is predicted within 2.1, 1.4 and 0.9 ΔE00. Its strength against
     lead white rests on the classic 18.5 : 1 tinting ratio of rutile to white lead and is uncertain by about 2×.
   *Antwerp blue* keeps its color and now tints as a quarter of Prussian blue (about 75 % inert base: Mayer, CAMEO). That is
   a recipe, not a measurement.
5. **Tubes known only by color** (`mixer/rgb10.rs`; 8 catalog tubes and any custom one). A smooth reflectance curve from
   the color, scattering 6.27·(Y/0.872)^0.4 per 100 µm (measured lead white, one fitted exponent), and at most five
   table pigments to carry it. Hiding now sets the film's opacity only, no longer the tube's strength in a mixture.

## Accuracy

Mean ΔE00 against measured mixtures. Mixbox 2.0 was run as a black box and only to keep score; nothing was fitted to,
or chosen by, its output. "Untuned" gives each mixer the colors and weights alone.

| Measured mixtures | n | engine 10 | engine 9 | Mixbox |
|---|---:|---:|---:|---:|
| Revigo oils, never fitted, named tubes | 12 | 2.75 | 2.68 | 10.42 (strengths tuned on all rows) |
| Revigo oils, every pair left out of its fit | 65 | 5.88 | 6.49 | 11.67 |
| Dichter 2023 oils, color only, untuned | 28 | 6.79 | 13.56 | 13.00 |
| Okumura 2005 acrylics, exam half, untuned | 59 | 9.27 | 12.41 | 10.98 |
| same, one strength per paint, left one out | 59 | 7.74 | 9.55 | 9.57 |
| Bath 00183 gum paints, color + color, untuned | 8 | 8.24 | 5.90 | 8.93 |

Items 3 and 4 came later, and the table is for the final build. Okumura's exam half and Bath were first scored once, on the
frozen design before them: 9.13, 7.60 and 8.59 in the last three rows. Mars red moved those through the color rule, which
builds on the table pigments. Both sets are no longer blind. Dichter helped fit the exponent. The engine-9 column is the
better of its two color-only paths.

Over Mixbox, the untuned Okumura lead is within noise (95% interval by paint -0.7 to 3.7), the tuned one is at its edge
(0.0 to 3.6), and Bath's eight mixtures are too few to tell. The Dichter and Revigo leads are clear. On all 65 Revigo rows,
mostly fitted, engine 10 is 2.45 and engine 9 1.86: the smoother curves give up some fit.

Cobalt was checked against LBNL's film, which no fit used: log K correlates 0.996 (engine 9: 0.965), peak 580 nm against
590 measured (engine 9: 560).

## Limits

- No open oil measurements of cadmium yellow with a blue were found; the cadmium greens rest on LBNL's acrylic films.
- No tint measurement was found for orange chrome, magenta, bone brown, bitumen, ultramarine ash, pale smalt or yellow lake.
- Strong dyes known only by color (phthalo, quinacridone, dioxazine) still come out 10–14 ΔE off.
- Okumura's data states no license. It was used to test only; no value from it is in the repository.

## Sources

Revigo and the chart spectra as in `pigment-mixer.md`. LBNL Pigment Database charts Y02, R04 and R05 (Levinson, Berdahl
and Akbari 2005; `scripts/pigment_data/lbnl-films.json`; the database states no reuse terms that were found). Otero et al.,
*Heritage Science* 5:46 (2017), CC BY 4.0 (`otero-chromates.json`). Golden Artist Colors, *Just Paint*, "Meeting a Ghost" (2021), a
data set offered for readers' own repositories (`golden-indian-yellow.json`). D. W. Dichter, *JAIC* 32 (2023) 70–78. Y. Okumura, M.S. thesis, RIT
(2005). Bath 00183 (CC BY 4.0).

    uv run --script scripts/build_engine10_tables.py
