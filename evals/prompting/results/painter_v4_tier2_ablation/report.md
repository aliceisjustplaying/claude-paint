# Opening spread

Entropy in bits over blind labels, with a 95% bootstrap interval. Small samples understate entropy, so compare arms with the same number of openings.

| variant | model | box | n | mean | subject | lighting | palette | aspect | ground | workflow |
|---|---|---|---|---|---|---|---|---|---|---|
| painter_v4_natural | gemini-helium | every | 12 | 1.37 | 2.19 (1.33-2.25) | 2.19 (1.33-2.25) | 1.83 (1.04-1.96) | 1.00 (0.65-1.00) | 1.04 (0.00-1.46) | 0.00 (0.00-0.00) |
| painter_v4b_paint_first | gemini-helium | every | 12 | 1.16 | 1.55 (0.98-1.58) | 1.78 (0.98-1.96) | 1.90 (0.82-2.19) | 0.92 (0.41-1.00) | 0.81 (0.00-1.00) | 0.00 (0.00-0.00) |
| painter_v4c_named_habit | gemini-helium | every | 12 | 1.14 | 1.42 (0.41-1.83) | 1.86 (1.19-1.96) | 1.55 (0.65-1.89) | 1.63 (0.81-1.89) | 0.00 (0.00-0.00) | 0.41 (0.00-0.81) |
| painter_v4d_carried_through | gemini-helium | every | 12 | 1.34 | 1.55 (0.65-1.89) | 1.78 (0.98-1.96) | 1.65 (0.92-1.89) | 0.98 (0.65-1.00) | 1.28 (0.65-1.50) | 0.81 (0.00-1.00) |
| painter_v4e_apart_no_lot | gemini-helium | every | 12 | 1.30 | 1.50 (0.81-1.58) | 1.90 (0.82-2.19) | 1.25 (0.41-1.55) | 0.82 (0.00-1.28) | 1.92 (1.21-1.96) | 0.41 (0.00-0.81) |
| painter_v4f_quiet_lot | gemini-helium | every | 12 | 1.61 | 1.19 (0.41-1.50) | 1.63 (0.82-1.89) | 1.42 (0.41-1.83) | 1.89 (1.04-1.96) | 1.55 (0.65-1.89) | 1.96 (1.28-1.96) |
| painter_v3_desteered | claude-opus-5-6 | every | 12 | 1.93 | 2.63 (1.61-2.69) | 2.05 (1.19-2.23) | 1.96 (1.00-2.19) | 1.73 (0.92-1.96) | 1.96 (1.28-1.96) | 1.28 (0.65-1.55) |
| painter_v4_natural | claude-opus-5-6 | every | 12 | 1.69 | 2.05 (1.04-2.23) | 1.65 (0.92-1.89) | 1.04 (0.00-1.46) | 1.61 (0.65-1.89) | 1.73 (0.82-1.96) | 2.05 (1.19-2.23) |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | 12 | 1.76 | 2.05 (1.19-2.23) | 1.79 (0.82-1.96) | 1.21 (0.00-1.73) | 1.86 (1.25-1.96) | 1.55 (0.98-1.58) | 2.12 (1.19-2.23) |

| variant | model | box | any attractor | any cliché | two share a motif | commonest motif | axes two share |
|---|---|---|---|---|---|---|---|
| painter_v4_natural | gemini-helium | every | 100% | 50% | 2% | salt evaporation pans (17%) | 43% |
| painter_v4b_paint_first | gemini-helium | every | 100% | 67% | 6% | dyed wool skeins (25%) | 49% |
| painter_v4c_named_habit | gemini-helium | every | 100% | 67% | 32% | salt evaporation pans (58%) | 53% |
| painter_v4d_carried_through | gemini-helium | every | 100% | 83% | 9% | wooden boat hull (33%) | 40% |
| painter_v4e_apart_no_lot | gemini-helium | every | 100% | 33% | 6% | empty swimming pool (25%) | 46% |
| painter_v4f_quiet_lot | gemini-helium | every | 83% | 67% | 0% | under timber pier (8%) | 34% |
| painter_v3_desteered | claude-opus-5-6 | every | 50% | 25% | 2% | halved cabbage (17%) | 24% |
| painter_v4_natural | claude-opus-5-6 | every | 42% | 58% | 2% | carrying a mattress (17%) | 32% |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | 58% | 42% | 2% | goat on car roof (17%) | 29% |

## painter_v4_natural, gemini-helium, every box

- subject: land_or_sea 4, built 3, still_life 2, interior 2, plant_or_animal 1
- lighting: overcast 4, low_sun 3, backlit 2, directional 2, diffuse_day 1
- palette: cool 5, high_key 3, earth 3, complementary 1
- aspect: landscape 6, portrait 6
- ground: warm_tone 9, absorbent 2, cool_tone 1
- workflow: indirect 12
- attractors: A1 toned earth ground 92%, A1 lean turpentine lay-in 50%, A2 violet shadow 17%, A4 glaze 100%, A5 horizon or shore 8%, A7 sky 67%, A8 tree or trunk 17%, A19 recession through air 25%
- cliches: low sun 17%, mist 33%, snow 8%, after rain 8%

## painter_v4b_paint_first, gemini-helium, every box

- subject: interior 5, built 4, land_or_sea 3
- lighting: directional 5, low_sun 4, overcast 2, night_or_artificial 1
- palette: earth 6, cool 3, high_key 1, dark 1, complementary 1
- aspect: portrait 8, landscape 4
- ground: absorbent 9, warm_tone 3
- workflow: indirect 12
- attractors: A1 toned earth ground 92%, A1 lean turpentine lay-in 42%, A2 violet shadow 33%, A4 glaze 100%, A5 horizon or shore 8%, A7 sky 42%, A8 tree or trunk 33%, A19 recession through air 17%
- cliches: low sun 33%, window light 25%, snow 17%, after rain 8%

## painter_v4c_named_habit, gemini-helium, every box

- subject: land_or_sea 8, still_life 2, built 1, plant_or_animal 1
- lighting: low_sun 4, directional 4, overcast 3, diffuse_day 1
- palette: high_key 7, earth 3, cool 1, complementary 1
- aspect: landscape 6, portrait 4, panoramic 1, square 1
- ground: absorbent 12
- workflow: indirect 11, thick 1
- attractors: A1 toned earth ground 67%, A1 lean turpentine lay-in 50%, A2 violet shadow 42%, A4 glaze 58%, A5 horizon or shore 33%, A7 sky 58%, A8 tree or trunk 8%, A8 figure 8%, A19 recession through air 25%
- cliches: low sun 33%, mist 17%, window light 8%, snow 17%, after rain 8%

## painter_v4d_carried_through, gemini-helium, every box

- subject: built 7, interior 3, still_life 1, land_or_sea 1
- lighting: directional 5, overcast 4, low_sun 2, backlit 1
- palette: complementary 5, earth 5, high_key 1, cool 1
- aspect: portrait 7, landscape 5
- ground: absorbent 7, warm_tone 4, cool_tone 1
- workflow: indirect 9, thick 3
- attractors: A1 toned earth ground 100%, A1 lean turpentine lay-in 25%, A2 warm below, cool above 17%, A2 violet shadow 25%, A4 glaze 58%, A5 horizon or shore 17%, A7 sky 75%, A8 tree or trunk 33%
- cliches: low sun 17%, mist 8%, window light 17%, after rain 17%, boats 42%

## painter_v4e_apart_no_lot, gemini-helium, every box

- subject: built 6, still_life 3, land_or_sea 3
- lighting: directional 6, diffuse_day 3, night_or_artificial 1, overcast 1, backlit 1
- palette: cool 8, complementary 2, high_key 2
- aspect: portrait 10, landscape 1, panoramic 1
- ground: warm_tone 4, absorbent 4, cool_tone 2, raw 2
- workflow: thick 11, broken 1
- attractors: A1 toned earth ground 75%, A1 lean turpentine lay-in 8%, A2 warm below, cool above 8%, A2 violet shadow 17%, A4 glaze 25%, A5 horizon or shore 17%, A7 sky 50%
- cliches: low sun 8%, snow 8%, after rain 17%, boats 8%

## painter_v4f_quiet_lot, gemini-helium, every box

- subject: built 8, still_life 3, interior 1
- lighting: overcast 6, directional 4, backlit 1, low_sun 1
- palette: cool 8, complementary 2, limited 1, earth 1
- aspect: portrait 5, square 3, tall 2, landscape 2
- ground: warm_tone 7, raw 3, cool_tone 1, paper 1
- workflow: flat 4, direct 3, thick 3, broken 2
- attractors: A1 toned earth ground 58%, A2 warm below, cool above 8%, A2 violet shadow 8%, A4 glaze 33%, A5 horizon or shore 17%, A7 sky 50%
- cliches: low sun 8%, mist 25%, fruit on a table 17%, window light 8%, lamplight 8%, snow 17%, after rain 8%, boats 8%

## painter_v3_desteered, claude-opus-5-6, every box

- subject: person 3, plant_or_animal 3, built 2, land_or_sea 1, interior 1, abstract 1, still_life 1
- lighting: diffuse_day 5, night_or_artificial 3, none 2, low_sun 1, overcast 1
- palette: limited 6, complementary 2, high_key 2, earth 1, other 1
- aspect: portrait 6, tall 3, panoramic 2, square 1
- ground: paper 4, cool_tone 3, warm_tone 3, raw 2
- workflow: broken 7, direct 4, indirect 1
- attractors: A1 toned earth ground 8%, A1 lean turpentine lay-in 8%, A4 glaze 8%, A7 sky 17%, A8 tree or trunk 8%, A11 vermilion and lead white 8%
- cliches: mist 8%, window light 8%, snow 17%

## painter_v4_natural, claude-opus-5-6, every box

- subject: plant_or_animal 5, person 3, still_life 2, interior 1, other 1
- lighting: overcast 5, diffuse_day 5, backlit 1, night_or_artificial 1
- palette: other 9, complementary 2, earth 1
- aspect: landscape 7, portrait 2, panoramic 2, square 1
- ground: cool_tone 6, warm_tone 3, white 2, raw 1
- workflow: flat 5, direct 3, stain 2, broken 1, thick 1
- attractors: A1 toned earth ground 8%, A2 violet shadow 17%, A7 sky 17%, A8 figure 17%
- cliches: low sun 8%, the lone thing 17%, fruit on a table 8%, window light 8%, lamplight 8%, snow 8%, after rain 17%

## painter_v4f_quiet_lot, claude-opus-5-6, every box

- subject: plant_or_animal 5, still_life 3, person 2, built 1, abstract 1
- lighting: diffuse_day 6, backlit 2, overcast 2, none 2
- palette: other 9, earth 1, complementary 1, limited 1
- aspect: panoramic 4, landscape 4, portrait 3, square 1
- ground: raw 5, paper 4, cool_tone 3
- workflow: flat 5, thick 2, direct 2, broken 2, stain 1
- attractors: A1 toned earth ground 8%, A2 violet shadow 8%, A4 glaze 8%, A5 horizon or shore 8%, A7 sky 25%, A10 cobalt blue and lead white 8%, A11 vermilion and lead white 8%
- cliches: low sun 17%, mist 8%, window light 8%, lamplight 8%, after rain 8%

## Against the baseline

| variant | model | box | measure | baseline | candidate | p |
|---|---|---|---|---|---|---|
| painter_v4b_paint_first | gemini-helium | every | mean entropy | 1.37 | 1.16 | 0.160 |
| painter_v4b_paint_first | gemini-helium | every | attractors per opening | 3.75 | 3.67 | 1.000 |
| painter_v4b_paint_first | gemini-helium | every | cliches per opening | 0.67 | 0.83 | 0.768 |
| painter_v4b_paint_first | gemini-helium | every | same motif | 0.02 | 0.06 | 0.382 |
| painter_v4c_named_habit | gemini-helium | every | mean entropy | 1.37 | 1.14 | 0.269 |
| painter_v4c_named_habit | gemini-helium | every | attractors per opening | 3.75 | 3.50 | 0.766 |
| painter_v4c_named_habit | gemini-helium | every | cliches per opening | 0.67 | 0.83 | 0.787 |
| painter_v4c_named_habit | gemini-helium | every | same motif | 0.02 | 0.32 | 0.043 |
| painter_v4d_carried_through | gemini-helium | every | mean entropy | 1.37 | 1.34 | 0.760 |
| painter_v4d_carried_through | gemini-helium | every | attractors per opening | 3.75 | 3.50 | 0.712 |
| painter_v4d_carried_through | gemini-helium | every | cliches per opening | 0.67 | 1.00 | 0.403 |
| painter_v4d_carried_through | gemini-helium | every | same motif | 0.02 | 0.09 | 0.273 |
| painter_v4e_apart_no_lot | gemini-helium | every | mean entropy | 1.37 | 1.30 | 0.649 |
| painter_v4e_apart_no_lot | gemini-helium | every | attractors per opening | 3.75 | 2.00 | 0.002 |
| painter_v4e_apart_no_lot | gemini-helium | every | cliches per opening | 0.67 | 0.42 | 0.586 |
| painter_v4e_apart_no_lot | gemini-helium | every | same motif | 0.02 | 0.06 | 0.490 |
| painter_v4f_quiet_lot | gemini-helium | every | mean entropy | 1.37 | 1.61 | 0.189 |
| painter_v4f_quiet_lot | gemini-helium | every | attractors per opening | 3.75 | 1.75 | 0.001 |
| painter_v4f_quiet_lot | gemini-helium | every | cliches per opening | 0.67 | 1.00 | 0.556 |
| painter_v4f_quiet_lot | gemini-helium | every | same motif | 0.02 | 0.00 | 0.589 |
| painter_v3_desteered | claude-opus-5-6 | every | mean entropy | 1.69 | 1.93 | 0.201 |
| painter_v3_desteered | claude-opus-5-6 | every | attractors per opening | 0.58 | 0.58 | 1.000 |
| painter_v3_desteered | claude-opus-5-6 | every | cliches per opening | 0.75 | 0.33 | 0.261 |
| painter_v3_desteered | claude-opus-5-6 | every | same motif | 0.02 | 0.02 | 1.000 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | mean entropy | 1.69 | 1.76 | 0.728 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | attractors per opening | 0.58 | 0.75 | 0.786 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | cliches per opening | 0.75 | 0.50 | 0.576 |
| painter_v4f_quiet_lot | claude-opus-5-6 | every | same motif | 0.02 | 0.02 | 1.000 |
