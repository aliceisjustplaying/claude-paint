# Claude Paint performance results

Eight short renders took 4.426 seconds in total, down from 7.443 seconds on the original build (1.68×, 40.5% less wall time). These are sums of per-scene medians. The first two passes measured 6.807 and 4.521 seconds on these scenes. The brushed ground reached 2.37×. In an open session a wet point probe reached 152.96× and a wet region probe reached 135.06×. A fresh CLI process for each wet point probe reached 4.10×.

Both project-wide goals remain open. The 90 tracked Rust files under the two crates’ src directories, including inline tests, went from 64,482 to 64,022 lines. The cumulative patch removes 2,085 lines and adds 1,625, down 460 lines (0.71%). This round removed 166 lines net. No historical fixtures or supported engines were removed. Most cold render time is still spent simulating paint exchange between bristles and pixels. Within a stroke, the paint left by one bristle affects the next. The benchmarks preserve that ordering.

## Changes on codex/paint-speed

Base commit `50310a56`. The live checkout and remote branches are unchanged.

- `fb197868` shares contact and deposition calculations between brush engines, moves lifted pigment layers and avoids repeated preparation of the same brush load.
- `299fcfff` batches checkpoint writes, shares the existing box blur, defers linen creation on ground-cache hits and reduces copying and scheduling in solvent steps.
- `2d3dce6f` lights a requested rectangle with shadows from the whole canvas. A regression test compares it to the same rectangle in a full render, bit for bit.
- `288d3c61` reuses prepared optics between commands, shares gallery rendering across frame writers, consolidates looks and surveys, parallelizes squint and saves the rollback file on first mutable access. Read-only Lua chunks can skip the backup.
- `540c91c1` consolidates legacy fir and broadleaf painting and shares point conversion with drawn outlines and rocks.
- `ec45ba83` shares the contact calculation across brush engines and drops zero-weight pixels before the second pass. During raw RGB ground preparation the wet buffer starts empty. The specialized path tracks the five primaries and three residuals that can be nonzero in those passes, while keeping stroke order and all ten paint properties. It returns to the general brush path before painting starts.
- `8352ac7a` calculates the crop and checks for a valid prepared ground before allocating the empty canvas.
- `06d8062a` and `02265276` use one volume-weighted pigment accumulator for brush pickup and transfer, normalize paint in place and reuse space for pigment mixtures.
- `abcf8581` keeps prepared views with their canvas across read-only commands. The first edit or canvas replacement releases them. Probe and preview can reuse the exact gallery pixels from a commit.
- `2a212a15` uses one list of replay switches for new paintings, saved headers and older logs. It also buffers request reads and resolves the studio path once for each log and witness check.
- `bce7a377` clips the destinations of displaced paint by row. `007f53d7` shares brush contact bounds, crop accounting and offscreen expenditure between kernels.
- `da7691f6` folds runs of eight zero bytes in the checkpoint digest into a single multiplication, preserving FNV-1a modulo 2⁶⁴.
- `00b588e5` shares leaf coverage and lighting between both legacy tree models. Broadleaf calculates mask and light in one walk. Growth keeps its distinct depth and mask order.

Prepared optics retain 32 bytes per pixel for one current canvas up to 5,760,000 pixels (about 176 MiB at the limit). The 12-byte-per-pixel gallery view is kept only when both fit that budget. Larger frames bypass the persistent cache. An active background display job can keep its own reference until it finishes. A cold probe after reopening may pay for preparation. These small fixtures do not establish performance or peak memory on full paintings.

## Measured wall time

macOS, Apple silicon, Rust 1.98.1, same machine and release settings for both builds. Three trials per workload, alternating which build ran first. The table uses the median of the three trial medians. Ratios use unrounded timings. The raw data and comparison script accompany the patch.

- Each live trial starts a fresh 600 × 300 sketch. Wet follows one broad paint chunk. Wait follows 1,440 simulated minutes. Commit times include server work through the reply. The sketch records hand frames. It omits the additional live JPEG made in a regular painting session.
- Point and region measure the socket round trip to the open server. Each trial includes the first request and 12 more at varying coordinates. CLI point includes a fresh client process for each of seven requests. Value and companions are crops. Companions includes the normal, gallery and relief PNGs. Squint is a whole view. Display work is synchronous for timings. Output comparison runs outside the timer.
- The last eight rows use 320 px wide scenes, each in a fresh process with ground caching off, including startup, state digest output and PNG export. The suffix 9 on mixed, wash and sampler selects engine 9. The r19 fixture uses its original log. The total is the sum of scene medians.

| Workload | Before (ms) | After (ms) | Speedup |
| --- | ---: | ---: | ---: |
| wet-commit | 1276.007 | 1129.313 | 1.13× |
| wet-point | 11.523 | 0.075 | 152.96× |
| wet-region | 11.773 | 0.087 | 135.06× |
| wet-value | 11.133 | 3.864 | 2.88× |
| wet-companions | 16.513 | 4.311 | 3.83× |
| wet-squint | 13.948 | 6.816 | 2.05× |
| wet-cli-point | 15.789 | 3.854 | 4.10× |
| wait-commit | 82.166 | 60.798 | 1.35× |
| wait-point | 8.265 | 0.067 | 123.59× |
| wait-region | 8.221 | 0.082 | 99.79× |
| wait-value | 8.797 | 4.051 | 2.17× |
| wait-companions | 13.081 | 3.999 | 3.27× |
| wait-squint | 12.058 | 6.077 | 1.98× |
| wait-cli-point | 11.172 | 3.219 | 3.47× |
| r19 | 2079.130 | 1327.364 | 1.57× |
| mixed | 185.149 | 171.772 | 1.08× |
| wash | 493.620 | 297.890 | 1.66× |
| ground | 1008.856 | 426.463 | 2.37× |
| sampler | 1439.818 | 785.352 | 1.83× |
| mixed9 | 197.462 | 185.142 | 1.07× |
| wash9 | 535.239 | 325.927 | 1.64× |
| sampler9 | 1503.287 | 906.509 | 1.66× |
| Sum of eight scene medians | 7442.560 | 4426.418 | 1.68× |

## Verification and limits

- Built both versions with `cargo build --release --locked --offline -p easel` (26.1 s original, 2.5 s incremental). `cargo check --workspace --all-features --tests --locked --offline` passed in 5.9 s. `git diff --check 50310a56` and a forward and reverse patch check passed.
- `python3 compare.py /path/to/before /path/to/after > comparison.csv` ran in 51.5 s. All 132 measurements matched by workload on SHA-256 of the checked outputs. The eight scenes matched across 22 chunk digests excluding elapsed time and all final PNG bytes. Live checks compare probe replies, PNGs and hand frames.
- `python3 verify.py /path/to/before /path/to/after` ran in 19.2 s. The 16 brush and brushed ground cases on engines 1, 2, 3, 4, 5, 7, 8 and 9, plus two legacy tree fixtures, matched on chunk digests and final PNG bytes. The second tree fixture glazes through both leaf models’ light and coverage masks. The script also checks for identical cached renders and automatic recovery from a truncated cache. Cache hit medians over seven runs were 66.87 ms before and 61.51 ms after.
- `python3 check_live.py /path/to/before /path/to/after` ran in 7.1 s. It compares four synchronous and asynchronous sessions, read-only chunks, failed edits, changes to wet paint, surveys, grid, value, edges, gallery, relief, file integrity and fragmented requests.
- Targeted `cargo test` runs checked ground specialization on full and cropped frames, drain behavior and deferred rollback with cache invalidation. All three passed (11.0 s for the two paint tests and 0.18 s for the easel test, including compilation).
- `TMPDIR=/private/tmp scripts/test` ran 60 checks in 133 s. **58 passed.** The registered knife-skim failure and a historical state tolerance failure in `thinner-check2` remain (exit 1 overall). Reference-package verification passed. The macOS runner also printed unsupported pkill session-option warnings.
- On the original source, the isolated `cargo test -p paint --lib -- --exact bristle::knife_skim::a_skimming_knife_keeps_its_light_on_wet_dark_paint` failed with identical luminance values (7.6 s with compilation and the paint features below). Both versions reported 0.43678316 wet and 0.8425079 dried. The test expects the wet result to exceed 85% of the dried one.
- The thinner report matched the original release's output byte for byte (SHA-256 `18c4f09d7cb0f21060d280606703b21b034940293f9fd68090445739e6922a3d`). The same overlap, rag and wait fixtures exceed engine-3 state tolerances with omitted and explicit zero thinner. All six reference images meet tolerance. No expected answers or tolerances were changed.

These checks sample behavior. They cannot establish equivalence for every painting.

## Reproducing the checks

Use clean copies of `50310a56` and `007f53d7`, each with its own Cargo target directory. The patch is the cumulative source diff from `50310a56`. It leaves expected results unchanged. Run from the repository root with the two release binary paths in `BEFORE` and `AFTER` and the folder containing the three Python scripts in `TOOLS`.

```sh
cargo build --release --locked --offline -p easel
cargo check --workspace --all-features --tests --locked --offline
TMPDIR=/private/tmp PYTHONDONTWRITEBYTECODE=1 scripts/test
cargo test --locked --offline -p paint --features 'hand-hook replay-effects' --config profile.test.debug=0 --lib -- --exact style::ground_optics_tests::rgb_primer_matches_general_exchange_in_full_and_cropped_frames engine7::exchange::tests::the_drain_switch_drains_as_in_engine_5
cargo test --locked --offline -p easel --features state-store --config profile.test.debug=0 --bin easel -- --exact session::tests::rollback_is_deferred_until_the_first_edit
python3 "$TOOLS/verify.py" "$BEFORE" "$AFTER"
python3 "$TOOLS/check_live.py" "$BEFORE" "$AFTER"
python3 "$TOOLS/compare.py" "$BEFORE" "$AFTER" > comparison.csv
```
