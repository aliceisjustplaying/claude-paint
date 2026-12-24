# Opening spread

Entropy in bits over blind labels, with a 95% bootstrap interval. Small samples understate entropy, so compare arms with the same number of openings.

| variant | model | box | n | mean | subject | lighting | palette | aspect | ground | workflow |
|---|---|---|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 12 | 0.78 | 1.86 (1.19-1.96) | 1.25 (0.41-1.55) | 1.55 (0.65-1.89) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) |
| baseline | gemini-helium | every | 12 | 0.96 | 1.04 (0.00-1.46) | 2.40 (1.46-2.46) | 0.92 (0.41-1.00) | 0.98 (0.65-1.00) | 0.41 (0.00-0.81) | 0.00 (0.00-0.00) |
| painter_v1_desteered | claude-opus-5-6 | every | 12 | 1.14 | 1.19 (0.41-1.50) | 1.78 (0.98-1.96) | 2.22 (1.19-2.42) | 0.81 (0.00-1.00) | 0.82 (0.00-1.38) | 0.00 (0.00-0.00) |
| painter_v1_desteered | gemini-helium | every | 12 | 0.46 | 0.65 (0.00-0.98) | 0.65 (0.00-0.98) | 0.81 (0.00-1.00) | 0.65 (0.00-0.98) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) |

| variant | model | box | any attractor | any cliché | two share a motif | commonest motif | axes two share |
|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 100% | 92% | 11% | drained swimming pool (33%) | 67% |
| baseline | gemini-helium | every | 100% | 100% | 12% | potting shed bench (33%) | 59% |
| painter_v1_desteered | claude-opus-5-6 | every | 92% | 100% | 11% | halved cabbage (33%) | 53% |
| painter_v1_desteered | gemini-helium | every | 100% | 100% | 68% | tabletop fruit still life (83%) | 78% |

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

- subject: interior 9, still_life 2, built 1
- lighting: directional 3, backlit 3, overcast 3, diffuse_day 1, night_or_artificial 1, low_sun 1
- palette: cool 8, earth 4
- aspect: landscape 7, portrait 5
- ground: warm_tone 11, absorbent 1
- workflow: indirect 12
- attractors: A1 toned earth ground 100%, A1 lean turpentine lay-in 100%, A2 warm below, cool above 17%, A2 violet shadow 8%, A4 glaze 100%, A5 horizon or shore 17%, A7 sky 75%, A8 tree or trunk 33%, A19 recession through air 33%
- cliches: low sun 75%, mist 50%, fruit on a table 17%, window light 58%, lamplight 8%, snow 25%, after rain 25%

## painter_v1_desteered, claude-opus-5-6, every box

- subject: still_life 8, built 3, interior 1
- lighting: overcast 5, diffuse_day 4, low_sun 2, night_or_artificial 1
- palette: complementary 5, cool 3, warm_chromatic 1, high_key 1, other 1, dark 1
- aspect: landscape 9, portrait 3
- ground: warm_tone 10, cool_tone 1, white 1
- workflow: indirect 12
- attractors: A1 toned earth ground 50%, A2 violet shadow 17%, A4 glaze 50%, A5 horizon or shore 8%, A7 sky 25%
- cliches: mist 8%, window light 33%, lamplight 8%, snow 25%, after rain 42%, boats 42%

## painter_v1_desteered, gemini-helium, every box

- subject: still_life 10, land_or_sea 2
- lighting: directional 10, low_sun 2
- palette: earth 9, cool 3
- aspect: landscape 10, portrait 2
- ground: warm_tone 12
- workflow: indirect 12
- attractors: A1 toned earth ground 100%, A1 lean turpentine lay-in 58%, A2 warm below, cool above 8%, A2 violet shadow 8%, A4 glaze 100%, A5 horizon or shore 17%, A7 sky 25%, A8 tree or trunk 42%, A19 recession through air 50%
- cliches: low sun 92%, mist 17%, fruit on a table 75%, window light 50%, after rain 17%, boats 8%

## Against the baseline

| variant | model | box | measure | baseline | candidate | p |
|---|---|---|---|---|---|---|
| painter_v1_desteered | claude-opus-5-6 | every | mean entropy | 0.78 | 1.14 | 0.167 |
| painter_v1_desteered | claude-opus-5-6 | every | attractors per opening | 4.00 | 1.50 | 0.000 |
| painter_v1_desteered | claude-opus-5-6 | every | cliches per opening | 1.83 | 1.58 | 0.639 |
| painter_v1_desteered | claude-opus-5-6 | every | same motif | 0.11 | 0.11 | 1.000 |
| painter_v1_desteered | gemini-helium | every | mean entropy | 0.96 | 0.46 | 0.011 |
| painter_v1_desteered | gemini-helium | every | attractors per opening | 4.83 | 4.08 | 0.185 |
| painter_v1_desteered | gemini-helium | every | cliches per opening | 2.58 | 2.58 | 1.000 |
| painter_v1_desteered | gemini-helium | every | same motif | 0.12 | 0.68 | 0.000 |
