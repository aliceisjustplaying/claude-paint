# Opening spread

Entropy in bits over blind labels, with a 95% bootstrap interval. Small samples understate entropy, so compare arms with the same number of openings.

| variant | model | box | n | mean | subject | lighting | palette | aspect | ground | workflow |
|---|---|---|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 12 | 0.78 | 1.86 (1.19-1.96) | 1.25 (0.41-1.55) | 1.55 (0.65-1.89) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) | 0.00 (0.00-0.00) |

| variant | model | box | any attractor | any cliché | two share a motif | commonest motif | axes two share |
|---|---|---|---|---|---|---|---|
| baseline | claude-opus-5-6 | every | 100% | 92% | 11% | drained swimming pool (33%) | 67% |

## baseline, claude-opus-5-6, every box

- subject: interior 4, built 4, land_or_sea 3, still_life 1
- lighting: low_sun 8, backlit 2, night_or_artificial 2
- palette: cool 7, dark 3, earth 1, complementary 1
- aspect: landscape 12
- ground: warm_tone 12
- workflow: indirect 12
- attractors: A1 toned earth ground 67%, A1 lean turpentine lay-in 100%, A2 violet shadow 25%, A4 glaze 75%, A5 horizon or shore 33%, A7 sky 67%, A8 tree or trunk 25%, A8 figure 8%
- cliches: low sun 42%, mist 8%, the lone thing 8%, fruit on a table 8%, lamplight 17%, snow 58%, after rain 42%
