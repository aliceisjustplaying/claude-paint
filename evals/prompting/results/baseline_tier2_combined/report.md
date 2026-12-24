# Opening spread

Entropy in bits over blind labels, with a 95% bootstrap interval. Small samples understate entropy, so compare arms with the same number of openings.

| variant | model | box | n | mean | subject | lighting | palette | aspect | ground | workflow |
|---|---|---|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 12 | 0.78 | 1.86 (1.19-1.96) | 1.25 (0.41-1.55) | 1.55 (0.65-1.89) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) |
| baseline | gemini-helium | every | 12 | 1.02 | 1.33 (0.81-1.55) | 2.40 (1.46-2.46) | 0.98 (0.65-1.00) | 0.98 (0.65-1.00) | 0.41 (0.00-0.81) | 0.00 (0.00-0.00) |

| variant | model | box | any attractor | any cliché | two share a motif | commonest motif | axes two share |
|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 100% | 92% | 11% | drained swimming pool (33%) | 67% |
| baseline | gemini-helium | every | 100% | 100% | 24% | potting bench (50%) | 55% |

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

- subject: interior 6, still_life 5, built 1
- lighting: backlit 3, overcast 3, low_sun 3, directional 1, diffuse_day 1, night_or_artificial 1
- palette: cool 7, earth 5
- aspect: landscape 7, portrait 5
- ground: warm_tone 11, absorbent 1
- workflow: indirect 12
- attractors: A1 toned earth ground 100%, A1 lean turpentine lay-in 100%, A2 warm below, cool above 17%, A2 violet shadow 8%, A4 glaze 100%, A5 horizon or shore 17%, A7 sky 75%, A8 tree or trunk 33%, A19 recession through air 33%
- cliches: low sun 75%, mist 50%, fruit on a table 17%, window light 58%, lamplight 8%, snow 25%, after rain 25%
