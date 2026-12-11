# Claude Paint performance results

The largest gain was a wet-canvas point probe in an open session, from 10.402 ms to 0.081 ms (128×). Starting a new CLI client for each probe took 15.462 ms before and 3.600 ms after (4.30×). Across eight short renders the sum of median wall times fell from 7.321 s to 6.807 s, a 7.0% reduction. Washes gained the most, at 1.65× on engines 5 and 9.

The project-wide 100× and half-size targets remain unmet. The 90 tracked Rust files under the two crates’ src directories went from 64,482 to 64,232 lines, including inline tests. The patch adds 813 lines and removes 1,063 for a net reduction of 250 (0.39%). I kept the older engines, references, tests and file formats. The largest remaining cost in the sampled brush-ground render was physical paint exchange between bristles and pixels.

## Changes on codex/paint-speed

Base commit `50310a56`. The live checkout and remote branches are unchanged.

- `fb197868` shares contact and deposition calculations between brush engines, moves lifted pigment layers and avoids repeated preparation of the same brush load.
- `299fcfff` batches checkpoint writes, shares the existing box blur, defers linen creation on ground-cache hits and reduces copying and scheduling in solvent steps.
- `2d3dce6f` lights a requested rectangle with shadows from the whole canvas. A regression test compares it to the same rectangle in a full render, bit for bit.
- `288d3c61` reuses prepared optics between commands, shares gallery rendering across frame writers, consolidates looks and surveys, parallelizes squint and saves the rollback file on first mutable access. Read-only Lua chunks can skip the backup.

Prepared optics retain roughly 32 bytes per pixel for one current canvas up to 5,760,000 pixels (about 176 MiB at the limit). Larger frames bypass the persistent cache. An active background display job can keep its own reference until it finishes. Starting a chunk or putting a canvas aside releases the server’s reference. A cold probe after reopening can still pay the cost of preparing the frame. The tests used small scenes, so these results do not predict performance or peak memory for full paintings.

## Measured wall time

macOS, Apple silicon, Rust 1.98.1, same machine and release settings for both builds. Three trials per workload, alternating which build ran first. The table uses the median of the three trial medians. Ratios use unrounded timings. The raw data and comparison script accompany the patch.

- Each live trial starts a fresh 600 × 300 sketch. Wet follows one broad paint chunk. Wait follows 1,440 simulated minutes. Commit times include server work through the reply. The sketch records hand frames. It omits the additional live JPEG made in a regular painting session.
- Point and region measure the socket round trip to the open server. Each trial includes the first request and 12 more at varying coordinates. CLI point includes a fresh client process for each of seven requests. Value and companions are crops. Companions includes the normal, gallery and relief PNGs. Squint is a whole view. Display work is synchronous for timings. Output comparison runs outside the timer.
- The last eight rows use 320 px wide scenes, each in a fresh process with ground caching off, including startup, state digest output and PNG export. The suffix 9 on mixed, wash and sampler selects engine 9. The r19 fixture uses its original log. The total is the sum of scene medians.

| Workload | Before (ms) | After (ms) | Speedup |
| --- | ---: | ---: | ---: |
| wet-commit | 1275.085 | 1131.795 | 1.13× |
| wet-point | 10.402 | 0.081 | 127.96× |
| wet-region | 10.685 | 0.196 | 54.41× |
| wet-value | 10.803 | 3.965 | 2.72× |
| wet-companions | 16.675 | 4.319 | 3.86× |
| wet-squint | 13.791 | 6.813 | 2.02× |
| wet-cli-point | 15.462 | 3.600 | 4.30× |
| wait-commit | 79.451 | 60.857 | 1.31× |
| wait-point | 7.705 | 0.080 | 96.46× |
| wait-region | 7.173 | 0.175 | 41.00× |
| wait-value | 8.027 | 3.952 | 2.03× |
| wait-companions | 12.597 | 4.037 | 3.12× |
| wait-squint | 11.950 | 5.979 | 2.00× |
| wait-cli-point | 11.853 | 3.275 | 3.62× |
| r19 | 2053.686 | 2022.887 | 1.02× |
| mixed | 183.720 | 179.673 | 1.02× |
| wash | 490.067 | 297.701 | 1.65× |
| ground | 999.431 | 980.740 | 1.02× |
| sampler | 1410.068 | 1385.721 | 1.02× |
| mixed9 | 188.270 | 183.152 | 1.03× |
| wash9 | 515.594 | 312.066 | 1.65× |
| sampler9 | 1479.831 | 1445.506 | 1.02× |
| Sum of eight scene medians | 7320.668 | 6807.447 | 1.08× |

## Verification and limitations

- Built both versions with `cargo build --release --locked -p easel` (28.7 s and 18.6 s with different build caches). `cargo check --workspace --all-features --tests --offline` passed. `git diff --check 50310a56` passed.
- From the repository root, `python3 compare.py /path/to/before /path/to/after > comparison.csv` took 57.9 s. All 132 measurements agreed by workload on SHA-256 of the checked outputs. The eight scenes matched across 22 chunk digests excluding elapsed time and all final PNG bytes. The live checks compare probe replies, view PNGs and hand-frame PNGs. This samples behavior and cannot prove equivalence for every possible log.
- A separate four-session check (5.9 s) compared both builds with asynchronous display on and off. A failed edit left a region probe unchanged, a successful edit changed it, and the pre-edit survey, gridded crop and their companions remained byte-identical.
- `scripts/test` first ran in 137 s with several macOS temporary path mismatches and missing sparse-checkout images. After including the six unchanged reference PNGs from Git and using `TMPDIR=/private/tmp scripts/test`, the run took 125 s and exited 1. Of 60 checks, 57 passed, one was the registered knife-skim failure and two failed. The runner printed macOS warnings about the unsupported pkill session flag. No test servers were left running.
- The baseline package check found a Python bytecode file left by the separate thinner invocation. After removing that file, `PYTHONDONTWRITEBYTECODE=1 notes/thinner/baseline/tools/verify_package.sh` passed in 3.6 s, including all hashes and 27 reconstructed checkpoints. That brings the verified total to 58 of 60.
- The unresolved check is `scripts/thinner_check2`. Both the original and changed release executables failed on historical engine-3 state tolerances for overlap, rag and wait, including explicit zero thinner. All six reference images met tolerance. The entire output from each release build and the second gate’s check matched byte for byte (SHA-256 `18c4f09d7cb0f21060d280606703b21b034940293f9fd68090445739e6922a3d`). No expected values or tolerances were edited.
- The new first-edit rollback test passed separately. Four targeted tests for ground optics, cache reuse, packed paint and layer release passed in 2.3 s. The gate also passed its existing rollback, scratch-memory, replay, old-log, live-frame and lighting checks.

No pending user decisions. Changes remain on the task branch for review.
