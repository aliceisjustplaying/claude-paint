# Claude Paint performance results

The sum of median wall times for eight short renders fell from 7.306 s to 4.521 s, a 38.1% reduction (1.62×). The previous pass measured 6.807 s for the same eight fixtures. The largest new improvement is the brushed ground at 2.13×. The largest total speedup is a wet-canvas point probe at 128.12× in an open session and 4.03× with CLI startup included.

The project-wide 100× and half-size targets remain unmet. Counting the 90 tracked Rust files under both crates’ src directories, including inline tests, the patch removes 1,543 lines and adds 1,249. The net change is 64,482 to 64,188 lines (294 fewer, 0.46%). I kept older engine behavior, file formats and reference checks. Timing samples still put most of the cold ground cost in paint exchange between bristles and pixels.

## Changes on codex/paint-speed

Base commit `50310a56`. The live checkout and remote branches are unchanged.

- `fb197868` shares contact and deposition calculations between brush engines, moves lifted pigment layers and avoids repeated preparation of the same brush load.
- `299fcfff` batches checkpoint writes, shares the existing box blur, defers linen creation on ground-cache hits and reduces copying and scheduling in solvent steps.
- `2d3dce6f` lights a requested rectangle with shadows from the whole canvas. A regression test compares it to the same rectangle in a full render, bit for bit.
- `288d3c61` reuses prepared optics between commands, shares gallery rendering across frame writers, consolidates looks and surveys, parallelizes squint and saves the rollback file on first mutable access. Read-only Lua chunks can skip the backup.
- `540c91c1` consolidates legacy fir and broadleaf painting and shares point conversion with drawn outlines and rocks.
- `ec45ba83` shares the contact calculation across brush engines and drops zero-weight pixels before the second pass. During raw RGB ground preparation the wet buffer starts empty. The specialized path tracks the five primaries and three residuals that can be nonzero in those passes, while keeping stroke order and all ten paint properties. It returns to the general brush path before painting starts.
- `8352ac7a` calculates the crop and checks for a valid prepared ground before allocating the empty canvas.

Prepared optics retain roughly 32 bytes per pixel for one current canvas up to 5,760,000 pixels (about 176 MiB at the limit). Larger frames bypass the persistent cache. An active background display job can keep its own reference until it finishes. Starting a chunk or putting a canvas aside releases the server’s reference. A cold probe after reopening can still pay the cost of preparing the frame. The tests used small scenes, so these results do not predict performance or peak memory for full paintings.

## Measured wall time

macOS, Apple silicon, Rust 1.98.1, same machine and release settings for both builds. Three trials per workload, alternating which build ran first. The table uses the median of the three trial medians. Ratios use unrounded timings. The raw data and comparison script accompany the patch.

- Each live trial starts a fresh 600 × 300 sketch. Wet follows one broad paint chunk. Wait follows 1,440 simulated minutes. Commit times include server work through the reply. The sketch records hand frames. It omits the additional live JPEG made in a regular painting session.
- Point and region measure the socket round trip to the open server. Each trial includes the first request and 12 more at varying coordinates. CLI point includes a fresh client process for each of seven requests. Value and companions are crops. Companions includes the normal, gallery and relief PNGs. Squint is a whole view. Display work is synchronous for timings. Output comparison runs outside the timer.
- The last eight rows use 320 px wide scenes, each in a fresh process with ground caching off, including startup, state digest output and PNG export. The suffix 9 on mixed, wash and sampler selects engine 9. The r19 fixture uses its original log. The total is the sum of scene medians.

| Workload | Before (ms) | After (ms) | Speedup |
| --- | ---: | ---: | ---: |
| wet-commit | 1270.918 | 1112.239 | 1.14× |
| wet-point | 10.965 | 0.086 | 128.12× |
| wet-region | 11.220 | 0.185 | 60.76× |
| wet-value | 10.046 | 3.979 | 2.52× |
| wet-companions | 16.410 | 4.696 | 3.49× |
| wet-squint | 13.882 | 6.818 | 2.04× |
| wet-cli-point | 16.073 | 3.992 | 4.03× |
| wait-commit | 82.446 | 61.867 | 1.33× |
| wait-point | 7.432 | 0.088 | 83.97× |
| wait-region | 7.647 | 0.185 | 41.28× |
| wait-value | 8.690 | 3.965 | 2.19× |
| wait-companions | 12.318 | 4.683 | 2.63× |
| wait-squint | 11.968 | 6.853 | 1.75× |
| wait-cli-point | 12.213 | 3.643 | 3.35× |
| r19 | 2056.041 | 1356.794 | 1.52× |
| mixed | 183.310 | 170.607 | 1.07× |
| wash | 484.621 | 294.117 | 1.65× |
| ground | 995.401 | 467.547 | 2.13× |
| sampler | 1406.486 | 827.950 | 1.70× |
| mixed9 | 188.677 | 180.534 | 1.05× |
| wash9 | 503.800 | 311.499 | 1.62× |
| sampler9 | 1487.351 | 912.138 | 1.63× |
| Sum of eight scene medians | 7305.687 | 4521.185 | 1.62× |

## Verification and limits

- `cargo build --release --locked --offline -p easel` built the original and final versions in 26.2 s and 8.5 s with different build caches. `cargo check --workspace --all-features --tests --locked --offline` passed in 6.5 s. `git diff --check 50310a56` passed.
- `python3 compare.py /path/to/before /path/to/after > comparison.csv` took 51.1 s from the repository root. All 132 measurements agreed by workload on the SHA-256 hashes of the checked outputs. The eight scenes matched across 22 chunk digests excluding elapsed time and all final PNG bytes. The live checks compare probe replies, PNGs and hand frames.
- `python3 verify.py /path/to/before /path/to/after` took 17.6 s and compared brush strokes and two brushed ground layers on engines 1, 2, 3, 4, 5, 7, 8 and 9. The 16 engine cases and one legacy tree scene agreed on chunk digests and final PNGs. The tree fixture produced 127 fir strokes and 4,339 broadleaf marks. The script also compares cache hits to a fresh render and tests automatic recovery from a truncated cache entry in isolated temporary directories. Median cache-hit wall time over seven runs was 65.83 ms before and 60.92 ms after.
- The separate ground tests passed in 1.5 s, including a new test comparing saved canvas bytes from the fast path and general brush calculation on whole and cropped frames. A separate four-session test (6.0 s) compared synchronous and asynchronous display, including rollback, edits, a survey, grid and companion images.
- `TMPDIR=/private/tmp scripts/test` ran 60 checks in 129 s. **58 passed.** The remaining results were the registered knife-skim failure and a historical state tolerance failure in `thinner-check2` (exit 1 overall). Reference-package verification passed. The macOS runner also printed unsupported pkill session-option warnings.
- The thinner report matched the original release's output byte for byte (SHA-256 `18c4f09d7cb0f21060d280606703b21b034940293f9fd68090445739e6922a3d`). The same overlap, rag and wait fixtures exceed engine-3 state tolerances with omitted and explicit zero thinner. All six reference images meet tolerance. No expected answers or tolerances were changed.

These checks sample behavior. They cannot establish equivalence for every painting. No pending user decisions.
