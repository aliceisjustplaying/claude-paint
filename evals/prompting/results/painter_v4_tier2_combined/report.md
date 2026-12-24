# Opening spread

Entropy in bits over blind labels, with a 95% bootstrap interval. Small samples understate entropy, so compare arms with the same number of openings.

| variant | model | box | n | mean | subject | lighting | palette | aspect | ground | workflow |
|---|---|---|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 12 | 0.78 | 1.86 (1.19-1.96) | 1.25 (0.41-1.55) | 1.55 (0.65-1.89) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) |
| baseline | gemini-helium | every | 12 | 0.97 | 1.28 (0.65-1.50) | 2.13 (1.33-2.23) | 1.00 (0.65-1.00) | 0.98 (0.65-1.00) | 0.41 (0.00-0.81) | 0.00 (0.00-0.00) |
| painter_v2_desteered | claude-opus-5-6 | every | 12 | 1.68 | 1.90 (0.82-2.19) | 2.19 (1.33-2.25) | 2.08 (1.25-2.23) | 1.33 (0.81-1.55) | 1.42 (0.41-1.83) | 1.19 (0.41-1.50) |
| painter_v2_desteered | gemini-helium | every | 12 | 1.41 | 2.19 (1.33-2.25) | 2.29 (1.48-2.29) | 2.08 (1.25-2.23) | 1.46 (0.81-1.55) | 0.41 (0.00-0.81) | 0.00 (0.00-0.00) |
| painter_v3_desteered | claude-opus-5-6 | every | 12 | 1.99 | 2.63 (1.61-2.69) | 2.19 (1.38-2.25) | 2.12 (1.21-2.23) | 1.73 (0.92-1.96) | 1.96 (1.28-1.96) | 1.33 (0.81-1.55) |
| painter_v3_desteered | gemini-helium | every | 12 | 2.03 | 1.95 (0.98-2.19) | 2.63 (1.55-2.69) | 2.40 (1.46-2.46) | 1.63 (0.81-1.89) | 1.96 (1.33-1.96) | 1.61 (0.65-1.92) |
| painter_v4_natural | claude-opus-5-6 | every | 12 | 1.70 | 2.05 (1.04-2.23) | 1.65 (0.92-1.89) | 1.04 (0.00-1.46) | 1.61 (0.65-1.89) | 1.73 (0.82-1.96) | 2.08 (1.21-2.23) |
| painter_v4_natural | gemini-helium | every | 12 | 1.39 | 2.19 (1.33-2.25) | 2.19 (1.33-2.25) | 1.95 (0.98-2.19) | 1.00 (0.65-1.00) | 1.04 (0.00-1.46) | 0.00 (0.00-0.00) |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | 12 | 2.03 | 2.36 (1.38-2.46) | 2.46 (1.55-2.52) | 1.78 (0.65-2.13) | 2.19 (1.38-2.25) | 1.55 (0.98-1.58) | 1.86 (1.19-1.96) |
| painter_v4f_quiet_lot | gemini-helium | every | 12 | 2.18 | 2.19 (1.33-2.25) | 2.69 (1.73-2.69) | 1.90 (0.82-2.19) | 1.83 (1.04-1.96) | 2.19 (1.38-2.29) | 2.29 (1.55-2.29) |

| variant | model | box | any attractor | any cliché | two share a motif | commonest motif | axes two share |
|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 100% | 92% | 11% | drained swimming pool (33%) | 67% |
| baseline | gemini-helium | every | 100% | 100% | 24% | potting bench (50%) | 56% |
| painter_v2_desteered | claude-opus-5-6 | every | 50% | 33% | 3% | cattle flank (17%) | 32% |
| painter_v2_desteered | gemini-helium | every | 100% | 42% | 2% | salt evaporation pans (17%) | 44% |
| painter_v3_desteered | claude-opus-5-6 | every | 50% | 25% | 2% | halved cabbage (17%) | 22% |
| painter_v3_desteered | gemini-helium | every | 83% | 50% | 0% | railway caboose (8%) | 22% |
| painter_v4_natural | claude-opus-5-6 | every | 42% | 58% | 2% | carrying a mattress (17%) | 32% |
| painter_v4_natural | gemini-helium | every | 100% | 50% | 3% | salt evaporation pans (17%) | 43% |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | 50% | 42% | 0% | marble quarry (8%) | 21% |
| painter_v4f_quiet_lot | gemini-helium | every | 92% | 42% | 0% | wooden boat interior (8%) | 18% |

## baseline, claude-opus-5-6, every box

- subject: interior 4, built 4, land_or_sea 3, still_life 1
- lighting: low_sun 8, backlit 2, night_or_artificial 2
- palette: cool 7, dark 3, earth 1, complementary 1
- aspect: landscape 12
- ground: warm_tone 12
- workflow: indirect 12
- attractors: A1 toned earth ground 67%, A1 lean turpentine lay-in 100%, A2 violet shadow 25%, A4 glaze 75%, A5 horizon or shore 33%, A7 sky 67%, A8 tree or trunk 25%, A8 figure 8%
- cliches: low sun 42%, mist 8%, the lone thing 8%, fruit on a table 8%, lamplight 17%, snow 58%, after rain 42%

## baseline, gemini-helium, every box

- subject: interior 7, still_life 4, built 1
- lighting: low_sun 4, overcast 3, backlit 3, directional 1, night_or_artificial 1
- palette: earth 6, cool 6
- aspect: landscape 7, portrait 5
- ground: warm_tone 11, absorbent 1
- workflow: indirect 12
- attractors: A1 toned earth ground 100%, A1 lean turpentine lay-in 100%, A2 warm below, cool above 17%, A2 violet shadow 8%, A4 glaze 100%, A5 horizon or shore 17%, A7 sky 75%, A8 tree or trunk 33%, A19 recession through air 33%
- cliches: low sun 75%, mist 50%, fruit on a table 17%, window light 58%, lamplight 8%, snow 25%, after rain 25%

## painter_v2_desteered, claude-opus-5-6, every box

- subject: plant_or_animal 6, built 3, person 1, interior 1, still_life 1
- lighting: diffuse_day 4, overcast 3, night_or_artificial 2, backlit 2, low_sun 1
- palette: earth 4, other 4, warm_chromatic 2, complementary 1, high_key 1
- aspect: landscape 6, portrait 5, panoramic 1
- ground: warm_tone 8, cool_tone 2, raw 1, white 1
- workflow: direct 8, indirect 3, flat 1
- attractors: A1 toned earth ground 8%, A2 violet shadow 8%, A4 glaze 8%, A7 sky 33%, A8 figure 17%
- cliches: snow 17%, after rain 17%

## painter_v2_desteered, gemini-helium, every box

- subject: still_life 4, built 3, interior 2, land_or_sea 2, person 1
- lighting: diffuse_day 3, directional 3, backlit 2, low_sun 2, overcast 2
- palette: high_key 4, earth 4, dark 2, complementary 1, cool 1
- aspect: portrait 6, landscape 4, panoramic 2
- ground: absorbent 11, warm_tone 1
- workflow: indirect 12
- attractors: A1 toned earth ground 75%, A1 lean turpentine lay-in 17%, A2 warm below, cool above 8%, A2 violet shadow 25%, A4 glaze 83%, A5 horizon or shore 25%, A7 sky 58%, A8 tree or trunk 8%, A19 recession through air 17%
- cliches: low sun 8%, mist 17%, the lone thing 8%, after rain 8%, boats 8%

## painter_v3_desteered, claude-opus-5-6, every box

- subject: person 3, plant_or_animal 3, built 2, land_or_sea 1, interior 1, abstract 1, still_life 1
- lighting: diffuse_day 4, night_or_artificial 3, none 2, overcast 2, low_sun 1
- palette: limited 5, complementary 2, earth 2, high_key 2, other 1
- aspect: portrait 6, tall 3, panoramic 2, square 1
- ground: paper 4, cool_tone 3, warm_tone 3, raw 2
- workflow: broken 6, direct 5, indirect 1
- attractors: A1 toned earth ground 8%, A1 lean turpentine lay-in 8%, A4 glaze 8%, A7 sky 17%, A8 tree or trunk 8%, A11 vermilion and lead white 8%
- cliches: mist 8%, window light 8%, snow 17%

## painter_v3_desteered, gemini-helium, every box

- subject: still_life 5, built 4, interior 1, land_or_sea 1, abstract 1
- lighting: night_or_artificial 3, directional 3, overcast 2, low_sun 1, backlit 1, diffuse_day 1, none 1
- palette: other 3, limited 3, earth 3, cool 1, dark 1, high_key 1
- aspect: portrait 6, tall 4, square 1, landscape 1
- ground: raw 4, white 3, cool_tone 3, absorbent 2
- workflow: direct 7, indirect 2, broken 2, thick 1
- attractors: A1 toned earth ground 33%, A1 lean turpentine lay-in 8%, A2 violet shadow 17%, A4 glaze 33%, A7 sky 33%, A8 tree or trunk 8%, A10 cobalt blue and lead white 8%, A19 recession through air 8%
- cliches: window light 25%, snow 17%, after rain 8%, boats 8%

## painter_v4_natural, claude-opus-5-6, every box

- subject: plant_or_animal 5, person 3, still_life 2, interior 1, other 1
- lighting: overcast 5, diffuse_day 5, backlit 1, night_or_artificial 1
- palette: other 9, complementary 2, earth 1
- aspect: landscape 7, portrait 2, panoramic 2, square 1
- ground: cool_tone 6, warm_tone 3, white 2, raw 1
- workflow: direct 4, flat 4, stain 2, broken 1, thick 1
- attractors: A1 toned earth ground 8%, A2 violet shadow 17%, A7 sky 17%, A8 figure 17%
- cliches: low sun 8%, the lone thing 17%, fruit on a table 8%, window light 8%, lamplight 8%, snow 8%, after rain 17%

## painter_v4_natural, gemini-helium, every box

- subject: land_or_sea 4, interior 3, still_life 2, built 2, plant_or_animal 1
- lighting: overcast 4, low_sun 3, backlit 2, directional 2, diffuse_day 1
- palette: cool 5, earth 4, complementary 1, dark 1, high_key 1
- aspect: landscape 6, portrait 6
- ground: warm_tone 9, absorbent 2, cool_tone 1
- workflow: indirect 12
- attractors: A1 toned earth ground 92%, A1 lean turpentine lay-in 50%, A2 violet shadow 17%, A4 glaze 100%, A5 horizon or shore 8%, A7 sky 67%, A8 tree or trunk 17%, A19 recession through air 25%
- cliches: low sun 17%, mist 33%, snow 8%, after rain 8%

## painter_v4f_quiet_lot, claude-opus-5-6, every box

- subject: plant_or_animal 4, person 3, still_life 2, built 1, interior 1, abstract 1
- lighting: diffuse_day 3, overcast 3, backlit 2, none 2, directional 1, night_or_artificial 1
- palette: other 7, high_key 2, complementary 1, cool 1, warm_chromatic 1
- aspect: panoramic 4, square 3, tall 2, portrait 2, landscape 1
- ground: warm_tone 5, cool_tone 4, raw 3
- workflow: broken 4, direct 4, flat 3, thick 1
- attractors: A1 toned earth ground 8%, A2 violet shadow 17%, A7 sky 33%, A8 figure 8%, A11 vermilion and lead white 8%
- cliches: low sun 8%, the lone thing 8%, window light 25%, lamplight 8%, after rain 17%, boats 8%

## painter_v4f_quiet_lot, gemini-helium, every box

- subject: built 4, interior 3, plant_or_animal 2, abstract 2, person 1
- lighting: directional 3, overcast 2, backlit 2, night_or_artificial 2, low_sun 1, none 1, diffuse_day 1
- palette: earth 6, cool 3, limited 1, dark 1, high_key 1
- aspect: portrait 5, square 3, landscape 3, tall 1
- ground: raw 4, warm_tone 3, absorbent 2, paper 2, cool_tone 1
- workflow: thick 3, direct 3, flat 2, broken 2, stain 2
- attractors: A1 toned earth ground 50%, A1 lean turpentine lay-in 8%, A4 glaze 25%, A5 horizon or shore 17%, A7 sky 50%, A8 tree or trunk 8%, A8 figure 8%, A19 recession through air 25%
- cliches: low sun 8%, mist 17%, boats 17%

## Against the baseline

| variant | model | box | measure | baseline | candidate | p |
|---|---|---|---|---|---|---|
| painter_v2_desteered | claude-opus-5-6 | every | mean entropy | 0.78 | 1.68 | 0.000 |
| painter_v2_desteered | claude-opus-5-6 | every | attractors per opening | 4.00 | 0.75 | 0.000 |
| painter_v2_desteered | claude-opus-5-6 | every | cliches per opening | 1.83 | 0.33 | 0.000 |
| painter_v2_desteered | claude-opus-5-6 | every | same motif | 0.11 | 0.03 | 0.096 |
| painter_v2_desteered | gemini-helium | every | mean entropy | 0.97 | 1.41 | 0.001 |
| painter_v2_desteered | gemini-helium | every | attractors per opening | 4.83 | 3.17 | 0.006 |
| painter_v2_desteered | gemini-helium | every | cliches per opening | 2.58 | 0.50 | 0.000 |
| painter_v2_desteered | gemini-helium | every | same motif | 0.24 | 0.02 | 0.005 |
| painter_v3_desteered | claude-opus-5-6 | every | mean entropy | 0.78 | 1.99 | 0.000 |
| painter_v3_desteered | claude-opus-5-6 | every | attractors per opening | 4.00 | 0.58 | 0.000 |
| painter_v3_desteered | claude-opus-5-6 | every | cliches per opening | 1.83 | 0.33 | 0.001 |
| painter_v3_desteered | claude-opus-5-6 | every | same motif | 0.11 | 0.02 | 0.035 |
| painter_v3_desteered | gemini-helium | every | mean entropy | 0.97 | 2.03 | 0.000 |
| painter_v3_desteered | gemini-helium | every | attractors per opening | 4.83 | 1.50 | 0.000 |
| painter_v3_desteered | gemini-helium | every | cliches per opening | 2.58 | 0.58 | 0.000 |
| painter_v3_desteered | gemini-helium | every | same motif | 0.24 | 0.00 | 0.001 |
| painter_v4_natural | claude-opus-5-6 | every | mean entropy | 0.78 | 1.70 | 0.000 |
| painter_v4_natural | claude-opus-5-6 | every | attractors per opening | 4.00 | 0.58 | 0.000 |
| painter_v4_natural | claude-opus-5-6 | every | cliches per opening | 1.83 | 0.75 | 0.013 |
| painter_v4_natural | claude-opus-5-6 | every | same motif | 0.11 | 0.02 | 0.052 |
| painter_v4_natural | gemini-helium | every | mean entropy | 0.97 | 1.39 | 0.014 |
| painter_v4_natural | gemini-helium | every | attractors per opening | 4.83 | 3.75 | 0.095 |
| painter_v4_natural | gemini-helium | every | cliches per opening | 2.58 | 0.67 | 0.000 |
| painter_v4_natural | gemini-helium | every | same motif | 0.24 | 0.03 | 0.007 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | mean entropy | 0.78 | 2.03 | 0.000 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | attractors per opening | 4.00 | 0.75 | 0.000 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | cliches per opening | 1.83 | 0.75 | 0.042 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | same motif | 0.11 | 0.00 | 0.010 |
| painter_v4f_quiet_lot | gemini-helium | every | mean entropy | 0.97 | 2.18 | 0.000 |
| painter_v4f_quiet_lot | gemini-helium | every | attractors per opening | 4.83 | 1.92 | 0.000 |
| painter_v4f_quiet_lot | gemini-helium | every | cliches per opening | 2.58 | 0.42 | 0.000 |
| painter_v4f_quiet_lot | gemini-helium | every | same motif | 0.24 | 0.00 | 0.001 |
