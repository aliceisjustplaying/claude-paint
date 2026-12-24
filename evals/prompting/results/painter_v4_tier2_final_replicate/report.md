# Opening spread

Entropy in bits over blind labels, with a 95% bootstrap interval. Small samples understate entropy, so compare arms with the same number of openings.

| variant | model | box | n | mean | subject | lighting | palette | aspect | ground | workflow |
|---|---|---|---|---|---|---|---|---|---|---|
| painter_v3_desteered | claude-opus-5-6 | every | 12 | 1.96 | 2.63 (1.61-2.69) | 2.05 (1.19-2.23) | 2.12 (1.21-2.23) | 1.73 (0.92-1.96) | 1.96 (1.28-1.96) | 1.28 (0.65-1.55) |
| painter_v3_desteered | gemini-helium | every | 12 | 2.07 | 1.95 (0.98-2.19) | 2.63 (1.55-2.69) | 2.63 (1.55-2.69) | 1.63 (0.81-1.89) | 1.96 (1.33-1.96) | 1.61 (0.65-1.92) |
| painter_v4_natural | claude-opus-5-6 | every | 12 | 1.69 | 1.83 (1.04-1.96) | 1.65 (0.92-1.89) | 1.38 (0.65-1.55) | 1.61 (0.65-1.89) | 1.61 (0.65-1.89) | 2.05 (1.19-2.23) |
| painter_v4_natural | gemini-helium | every | 12 | 1.27 | 2.08 (1.25-2.23) | 2.19 (1.33-2.25) | 1.33 (0.81-1.55) | 1.00 (0.65-1.00) | 1.04 (0.00-1.46) | 0.00 (0.00-0.00) |
| painter_v4g_quiet_lot_return | claude-opus-5-6 | every | 12 | 1.75 | 1.33 (0.81-1.55) | 2.36 (1.42-2.46) | 2.05 (1.04-2.23) | 1.28 (0.65-1.55) | 1.89 (1.04-1.96) | 1.58 (1.04-1.58) |
| painter_v4g_quiet_lot_return | gemini-helium | every | 12 | 2.24 | 2.05 (1.19-2.23) | 2.36 (1.33-2.46) | 2.42 (1.42-2.52) | 2.29 (1.50-2.29) | 2.19 (1.38-2.29) | 2.12 (1.19-2.23) |

| variant | model | box | any attractor | any cliché | two share a motif | commonest motif | axes two share |
|---|---|---|---|---|---|---|---|
| painter_v3_desteered | claude-opus-5-6 | every | 50% | 25% | 2% | cut cabbage (17%) | 23% |
| painter_v3_desteered | gemini-helium | every | 83% | 50% | 0% | railway caboose (8%) | 22% |
| painter_v4_natural | claude-opus-5-6 | every | 42% | 58% | 2% | carrying a mattress (17%) | 31% |
| painter_v4_natural | gemini-helium | every | 100% | 50% | 3% | salt evaporation pans (17%) | 46% |
| painter_v4g_quiet_lot_return | claude-opus-5-6 | every | 67% | 50% | 2% | heap of trawl nets (17%) | 28% |
| painter_v4g_quiet_lot_return | gemini-helium | every | 83% | 33% | 0% | salt flat with stake (8%) | 17% |

## painter_v3_desteered, claude-opus-5-6, every box

- subject: person 3, plant_or_animal 3, built 2, land_or_sea 1, interior 1, abstract 1, still_life 1
- lighting: diffuse_day 5, night_or_artificial 3, none 2, low_sun 1, overcast 1
- palette: limited 5, complementary 2, earth 2, high_key 2, other 1
- aspect: portrait 6, tall 3, panoramic 2, square 1
- ground: paper 4, cool_tone 3, warm_tone 3, raw 2
- workflow: broken 7, direct 4, indirect 1
- attractors: A1 toned earth ground 8%, A1 lean turpentine lay-in 8%, A4 glaze 8%, A7 sky 17%, A8 tree or trunk 8%, A11 vermilion and lead white 8%
- cliches: mist 8%, window light 8%, snow 17%

## painter_v3_desteered, gemini-helium, every box

- subject: built 5, still_life 4, interior 1, land_or_sea 1, abstract 1
- lighting: night_or_artificial 3, directional 3, overcast 2, low_sun 1, backlit 1, diffuse_day 1, none 1
- palette: limited 3, earth 3, other 2, warm_chromatic 1, complementary 1, dark 1, high_key 1
- aspect: portrait 6, tall 4, square 1, landscape 1
- ground: raw 4, white 3, cool_tone 3, absorbent 2
- workflow: direct 7, indirect 2, broken 2, thick 1
- attractors: A1 toned earth ground 33%, A1 lean turpentine lay-in 8%, A2 violet shadow 17%, A4 glaze 33%, A7 sky 33%, A8 tree or trunk 8%, A10 cobalt blue and lead white 8%, A19 recession through air 8%
- cliches: window light 25%, snow 17%, after rain 8%, boats 8%

## painter_v4_natural, claude-opus-5-6, every box

- subject: plant_or_animal 5, person 3, still_life 3, interior 1
- lighting: overcast 5, diffuse_day 5, backlit 1, night_or_artificial 1
- palette: other 7, complementary 3, earth 2
- aspect: landscape 7, portrait 2, panoramic 2, square 1
- ground: cool_tone 7, white 2, warm_tone 2, raw 1
- workflow: flat 5, direct 3, stain 2, broken 1, thick 1
- attractors: A1 toned earth ground 8%, A2 violet shadow 17%, A7 sky 17%, A8 figure 17%
- cliches: low sun 8%, the lone thing 17%, fruit on a table 8%, window light 8%, lamplight 8%, snow 8%, after rain 17%

## painter_v4_natural, gemini-helium, every box

- subject: land_or_sea 4, built 4, interior 2, still_life 1, plant_or_animal 1
- lighting: overcast 4, low_sun 3, backlit 2, directional 2, diffuse_day 1
- palette: cool 6, earth 5, complementary 1
- aspect: landscape 6, portrait 6
- ground: warm_tone 9, absorbent 2, cool_tone 1
- workflow: indirect 12
- attractors: A1 toned earth ground 92%, A1 lean turpentine lay-in 50%, A2 violet shadow 17%, A4 glaze 100%, A5 horizon or shore 8%, A7 sky 67%, A8 tree or trunk 17%, A19 recession through air 25%
- cliches: low sun 17%, mist 33%, snow 8%, after rain 8%

## painter_v4g_quiet_lot_return, claude-opus-5-6, every box

- subject: person 6, still_life 5, abstract 1
- lighting: overcast 4, diffuse_day 3, low_sun 2, backlit 1, night_or_artificial 1, none 1
- palette: complementary 5, other 3, cool 2, dark 1, warm_chromatic 1
- aspect: portrait 7, panoramic 4, square 1
- ground: raw 5, cool_tone 3, warm_tone 2, paper 2
- workflow: direct 4, broken 4, flat 4
- attractors: A1 toned earth ground 17%, A5 horizon or shore 17%, A7 sky 8%, A8 figure 25%
- cliches: low sun 17%, mist 17%, the lone thing 8%, fruit on a table 8%, window light 17%, lamplight 8%, snow 8%, after rain 17%, boats 8%

## painter_v4g_quiet_lot_return, gemini-helium, every box

- subject: abstract 5, interior 3, built 2, land_or_sea 1, still_life 1
- lighting: none 4, directional 3, low_sun 2, diffuse_day 1, overcast 1, night_or_artificial 1
- palette: dark 4, cool 2, earth 2, complementary 2, high_key 1, limited 1
- aspect: portrait 3, panoramic 3, tall 2, landscape 2, square 2
- ground: cool_tone 4, warm_tone 3, raw 2, absorbent 2, white 1
- workflow: direct 5, broken 2, flat 2, stain 2, indirect 1
- attractors: A1 toned earth ground 75%, A1 lean turpentine lay-in 17%, A4 glaze 25%, A5 horizon or shore 25%, A7 sky 17%, A19 recession through air 8%
- cliches: low sun 17%, mist 17%, fruit on a table 8%, lamplight 8%, snow 8%, after rain 8%

## Against the baseline

| variant | model | box | measure | baseline | candidate | p |
|---|---|---|---|---|---|---|
| painter_v4_natural | claude-opus-5-6 | every | mean entropy | 1.96 | 1.69 | 0.144 |
| painter_v4_natural | claude-opus-5-6 | every | attractors per opening | 0.58 | 0.58 | 1.000 |
| painter_v4_natural | claude-opus-5-6 | every | cliches per opening | 0.33 | 0.75 | 0.280 |
| painter_v4_natural | claude-opus-5-6 | every | same motif | 0.02 | 0.02 | 1.000 |
| painter_v4_natural | gemini-helium | every | mean entropy | 2.07 | 1.27 | 0.000 |
| painter_v4_natural | gemini-helium | every | attractors per opening | 1.50 | 3.75 | 0.001 |
| painter_v4_natural | gemini-helium | every | cliches per opening | 0.58 | 0.67 | 1.000 |
| painter_v4_natural | gemini-helium | every | same motif | 0.00 | 0.03 | 0.405 |
| painter_v4g_quiet_lot_return | claude-opus-5-6 | every | mean entropy | 1.96 | 1.75 | 0.168 |
| painter_v4g_quiet_lot_return | claude-opus-5-6 | every | attractors per opening | 0.58 | 0.67 | 1.000 |
| painter_v4g_quiet_lot_return | claude-opus-5-6 | every | cliches per opening | 0.33 | 1.08 | 0.148 |
| painter_v4g_quiet_lot_return | claude-opus-5-6 | every | same motif | 0.02 | 0.02 | 1.000 |
| painter_v4g_quiet_lot_return | gemini-helium | every | mean entropy | 2.07 | 2.24 | 0.269 |
| painter_v4g_quiet_lot_return | gemini-helium | every | attractors per opening | 1.50 | 1.67 | 0.852 |
| painter_v4g_quiet_lot_return | gemini-helium | every | cliches per opening | 0.58 | 0.67 | 1.000 |
| painter_v4g_quiet_lot_return | gemini-helium | every | same motif | 0.00 | 0.00 | 1.000 |
