# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.4.2", "scipy==1.17.1"]
# ///
"""Engine 10's pigment tables: calibrated10.bin, researched10.bin and tints10.bin (notes/pigment-mixer10.md).

calibrated10: engine 9's model, data and split (Revigo, CC0), refitted with raw spectra weighted 0.3 (was 0.05) and a
curvature penalty of 0.03 (was 0.01). Engine 9's fit let absorption and scattering carry opposite spikes at 550 nm that
cancel only between paints fitted together. The starting point and prior come from the pure films alone.
researched10: engine 9's table with the three cadmium yellows and Mars red replaced. The cadmiums' K/S and S profiles are
LBNL's measured cadmium films, placed at each tube's own absorption edge (its chart spectrum) and scaled to its engine-9
scattering. Mars red is LBNL's red oxide film at its engine-9 scattering.
tints10: four tubes engine 9 knew only by color. Barium, strontium and zinc yellow have Otero's measured color and tinting
strength; Indian yellow is solved from Golden's measured oil films of the genuine pigment and its white tints.

    uv run --script scripts/build_engine10_tables.py [--out-dir DIR]
"""
import argparse
import contextlib
import hashlib
import io
import json
import os
import sys
import tempfile
from pathlib import Path

os.environ["OPENBLAS_NUM_THREADS"] = "1"
sys.dont_write_bytecode = True
import numpy as np
from scipy.optimize import least_squares
from scipy.sparse import eye, lil_matrix, vstack

import build_pigment_tables as gen
import researched_pigments
from calibrate_pigments9 import mass_to_volume, paint_densities
from pigment_basis_select import measured_colour, oklab

RAW, SMOOTH, PRIOR = .3, .03, .001
CADMIUMS = ("pale cadmium", "cadmium yellow", "deep cadmium")
NM = np.arange(380, 751, 10.)


def pure_film_prior(order, spectra, samples, rows):
    """log K and log S of each paint from its own pure film over black and white; flat where there is none."""
    prior = np.zeros((len(order), 2, 31))
    prior[:, 0] = np.log(20.)
    for sid in rows:
        present = [n for n, c in zip(*samples[sid]) if c > 0]
        if len(present) != 1:
            continue
        backs = np.array([gen.inside(spectra[sid + f]) for f in ("_b", "_w")])
        seen = np.array([spectra[sid + f] for f in ("_ob", "_ow")])
        for w in range(31):
            def residual(p):
                return np.r_[gen.saunderson(gen.film(np.exp(p[0]), np.exp(p[1]), backs[:, w]), True) - seen[:, w], .001 * p]
            starts = ([0, 0], [2, -1], [-1, 1], [3, 1], [1, 3])
            prior[order.index(present[0]), :, w] = min((least_squares(residual, s, bounds=(-9, 9)) for s in starts), key=lambda r: r.cost).x
    return prior


def calibrate():
    legacy = json.loads((gen.OUT / "calibrated.json").read_text())
    order, densities = legacy["order"], paint_densities()
    _, spectra, samples = gen.load_data()
    rows = [s for s, (n, f) in samples.items() if s + "_ow" in spectra and all(p in order for p, c in zip(n, f) if c > 0)]
    prior = pure_film_prior(order, spectra, samples, rows)
    ids = [s for s in rows if s in legacy["joint_fit_samples"]]
    assert set(ids) == set(legacy["joint_fit_samples"]) and not set(ids) & set(legacy["test_set"])
    shares = np.zeros((len(ids), len(order)))
    for i, sid in enumerate(ids):
        for name, volume in zip(samples[sid][0], mass_to_volume(*samples[sid], densities)):
            if volume > 0:
                shares[i, order.index(name)] += volume
    backs = np.array([[gen.inside(spectra[s + f]) for f in ("_b", "_w")] for s in ids])
    seen = np.array([[spectra[s + f] for f in ("_ob", "_ow")] for s in ids])
    matrix = gen.spectral_array("XYZ_RGB") @ gen.spectral_array("CMF")
    visible = matrix[:, 2:33].copy()
    visible[:, 0] += matrix[:, :2].sum(1)
    visible[:, -1] += matrix[:, 33:].sum(1)
    reference = np.array(legacy["reference_substrate"])[2:33]
    labs = np.array([oklab(measured_colour(spectra, s, matrix)) for s in ids])

    def residual(values, at):
        k, s = np.einsum("ij,jkl->kil", shares[at], values)
        rgb = np.clip(gen.saunderson(gen.film(k, s, reference), False) @ visible.T, 0, 1)
        raw = gen.saunderson(gen.film(k[:, None], s[:, None], backs[at]), True) - seen[at]
        return np.array([oklab(c) for c in rgb]) - labs[at], raw

    values, shape = np.exp(prior), prior.shape
    inner = lambda v: np.clip(np.log(v).ravel(), -8.99, 8.99)
    for _ in range(6):
        for p in range(len(order)):
            at = np.flatnonzero(shares[:, p])

            def objective(x):
                trial = values.copy()
                trial[p] = np.exp(x.reshape(2, 31))
                colour, raw = residual(trial, at)
                return np.r_[colour.ravel(), RAW * raw.ravel(), PRIOR * (x - prior[p].ravel()), SMOOTH * np.diff(x.reshape(2, 31), n=2, axis=1).ravel()]

            fit = least_squares(objective, inner(values[p]), bounds=(-9, 9), max_nfev=60, ftol=1e-6, xtol=1e-6, gtol=1e-7)
            values[p] = np.exp(fit.x.reshape(2, 31))
    n, size = len(ids), prior.size
    pattern, bend = lil_matrix((n * 65, size), dtype=int), lil_matrix((len(order) * 58, size), dtype=int)
    for i in range(n):
        for p in np.flatnonzero(shares[i]):
            for ks in range(2):
                for w in range(31):
                    column = (p * 2 + ks) * 31 + w
                    pattern[i * 3:i * 3 + 3, column] = 1
                    pattern[n * 3 + i * 62 + w, column] = pattern[n * 3 + i * 62 + 31 + w, column] = 1
    for a in range(len(order) * 2):
        for w in range(29):
            bend[a * 29 + w, a * 31 + w:a * 31 + w + 3] = 1

    def objective(x):
        colour, raw = residual(np.exp(x.reshape(shape)), np.arange(n))
        return np.r_[colour.ravel(), RAW * raw.ravel(), PRIOR * (x - prior.ravel()), SMOOTH * np.diff(x.reshape(shape), n=2, axis=2).ravel()]

    fit = least_squares(objective, inner(values), bounds=(-9, 9), max_nfev=50, ftol=1e-6, xtol=1e-6, gtol=1e-7,
                        jac_sparsity=vstack([pattern.tocsr(), eye(size, format="csr"), bend.tocsr()]))
    values = np.exp(fit.x.reshape(shape))
    return order, ids, legacy["test_set"], np.concatenate([np.repeat(values[:, :, :1], 2, 2), values, np.repeat(values[:, :, -1:], 5, 2)], 2)


def chart_spectra():
    """The tubes' chart reflectances on the engine's wavelengths, as engine 9's own builder resamples them."""
    found, build = {}, researched_pigments.build

    def keep(entries, *args, **kwargs):
        found.update({e["name"]: researched_pigments.resample(e["source_nm"], e["source_reflectance"])[0] for e in entries})
        return build(entries, *args, **kwargs)

    out = gen.OUT
    with tempfile.TemporaryDirectory() as scratch, contextlib.redirect_stdout(io.StringIO()):
        for path in out.iterdir():
            if path.is_file():
                (Path(scratch) / path.name).write_bytes(path.read_bytes())
        gen.OUT, researched_pigments.build = Path(scratch), keep
        try:
            gen.build_researched()
        finally:
            gen.OUT, researched_pigments.build = out, build
    return found


def edge(reflectance):
    """The wavelength where a reflectance has risen half way from its blue level to its red one."""
    low, high = reflectance[(NM >= 400) & (NM <= 460)].mean(), reflectance[(NM >= 660) & (NM <= 720)].mean()
    half = (low + high) / 2
    i = np.flatnonzero((reflectance[:-1] < half) & (reflectance[1:] >= half))[-1]
    return NM[i] + 10 * (half - reflectance[i]) / (reflectance[i + 1] - reflectance[i])


def cadmiums(table, order):
    source = json.loads((gen.ROOT / "scripts/pigment_data/lbnl-films.json").read_text())
    assert source["wavelengths_nm"] == NM.astype(int).tolist()
    films = [{k: np.array(source[c][k]) for k in "KS"} for c in ("yellow", "orange")]
    edges = [edge(gen.saunderson(gen.km(f["K"] / f["S"]), False)) for f in films]
    charts, placed = chart_spectra(), {}
    for name in CADMIUMS:
        at = edge(charts[name])
        share = np.clip((at - edges[0]) / (edges[1] - edges[0]), 0, 1)

        def profile(of):
            ends = [np.log(np.interp(NM - at, NM - e, of(f))) for f, e in zip(films, edges)]
            return np.exp((1 - share) * ends[0] + share * ends[1])

        scatter = profile(lambda f: f["S"])
        scatter *= table[order.index(name), 1, 0] / scatter[NM > at + 15].mean()
        table[order.index(name)] = profile(lambda f: f["K"] / f["S"]) * scatter, scatter
        placed[name] = round(float(at), 1)
    return table, placed


def mars_red(table, order):
    film = json.loads((gen.ROOT / "scripts/pigment_data/lbnl-films.json").read_text())["mars_red"]
    seen = gen.spectral_array("CMF")[1]
    i, scatter = order.index("Mars red"), np.array(film["S"])
    table[i] = np.array([film["K"], film["S"]]) * (seen @ table[i, 1]) / (seen @ scatter)
    return table


def tinting_strength(paint, white, reference):
    """How far `white` dilutes a 100 um film before its deepest reflectance, 400-700 nm, reaches 40 % (ASTM D4838)."""
    low, high = -9., 0.
    for _ in range(40):
        mid = (low + high) / 2
        k, s = np.exp(mid) * paint + (1 - np.exp(mid)) * white
        if gen.saunderson(gen.film(k, s, reference), False)[2:33].min() > .4:
            low = mid
        else:
            high = mid
    return np.exp(-(low + high) / 2)


def chromate(entry, white, lead_chromate, reference, to_xyz):
    """A single absorption edge whose place, width, plateau and sloping foot give the measured color and strength.

    Scattering is the color-only rule's (crates/paint/src/mixer/rgb10.rs). The measured inflection is not fitted."""
    target, full = np.array(entry["lab"]), to_xyz.sum(1)
    lightness = ((target[0] + 16) / 116) ** 3
    scatter = np.full(38, 6.27 * (lightness / .872) ** .4)
    wanted = entry["strength"] * tinting_strength(lead_chromate, white, reference)

    def paint(x):
        at, width, level, plateau, slope = x
        foot = level + slope * (NM - 560) / 100
        return np.array([np.exp(np.minimum(foot + (plateau - foot) / (1 + np.exp(np.clip((NM - at) / np.exp(width), -50, 50))), 8.5)), scatter])

    def miss(x):
        shown = to_xyz @ gen.saunderson(gen.film(*paint(x), reference), False) / full
        f = np.where(shown > 216 / 24389, np.cbrt(shown), (24389 / 27 * shown + 16) / 116)
        lab = np.array([116 * f[1] - 16, 500 * (f[0] - f[1]), 200 * (f[1] - f[2])])
        return np.r_[lab - target, 20 * np.log(tinting_strength(paint(x), white, reference) / wanted), .3 * x[4]]

    # A level foot first: the slope then moves only where the color asks for it.
    low, high = np.array([385, .7, -9, 1, -6]), np.array([560, 3.8, 1, 8.5, 2])
    starts = [[at, width, -4., 5.] for at in (440, 480, 505) for width in (1.5, 2.6)]
    level = min((least_squares(lambda x: miss(np.r_[x, 0]), x, bounds=(low[:4], high[:4]), max_nfev=60) for x in starts), key=lambda r: r.cost).x
    fits = [least_squares(miss, np.r_[level, slope], bounds=(low, high), max_nfev=80) for slope in (0., -2.)]
    return paint(min(fits, key=lambda r: r.cost).x)


def indian_yellow(white):
    """K and S per um of genuine Indian yellow from five oil films, scaled to a tube of half oil by weight.

    The scale rests on rutile tinting 18.5 times as strongly as white lead by weight (Shreve, Chemical Process Industries)."""
    data = json.loads((gen.ROOT / "scripts/pigment_data/golden-indian-yellow.json").read_text())
    band, ratio = slice(2, 33), NM[2:33] / 550
    violet = np.where(NM[band] < 415, .25, 0) + 1e-5
    ground = np.full(31, gen.inside(.9))
    films = [(f["white_g"], f["wet_gap_mil"] * 12.7, np.array(f["reflectance"])[band]) for f in data["films"]]
    share = lambda grams: np.array([.05 / 1.6, grams / 4.1]) / (.05 / 1.6 + grams / 4.1 + .1 / .93)

    def miss(x):
        k, s = np.exp(x[:31]), np.exp(x[31] + x[32] * np.log(ratio))
        white_k, white_s = np.exp(x[35]) * violet, np.exp(x[33] + x[34] * np.log(ratio))
        out = []
        for grams, thick, seen in films:
            y, w = share(grams) * thick
            out.append(gen.saunderson(gen.film(y * k + w * white_k, y * s + w * white_s, ground), True) - seen)
        return np.r_[np.concatenate(out), .02 * np.diff(x[:31], n=2), .02 * (x[33] - np.log(2.8)), .02 * (x[34] + 1.4), .02 * (x[32] + 1), .02 * x[35]]

    x = least_squares(miss, np.r_[np.linspace(1, -5, 31), np.log(.05), -1., np.log(2.8), -1.4, 0.], max_nfev=300).x
    extend = lambda v: np.r_[[v[0]] * 2, v, [v[-1]] * 5]
    lead = np.exp(x[33]) * (6.8 / 4.1) / 18.5 * .478
    pigment = (.5 / 1.6) / (.5 / 1.6 + .5 / .93)
    return np.array([extend(np.exp(x[:31])), extend(np.exp(x[31] + x[32] * np.log(ratio)))]) * pigment * white[1].mean() / lead


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out-dir", type=Path, default=gen.OUT)
    out = parser.parse_args().out_dir
    order, ids, test, values = calibrate()
    names = json.loads((gen.OUT / "researched.json").read_text())["order"]
    table = np.frombuffer((gen.OUT / "researched.bin").read_bytes(), "<f4").reshape(len(names), 2, 38).astype(float)
    table, edges = cadmiums(table.copy(), names)
    table = mars_red(table, names)
    white, lead_chromate = values[order.index("LeadWhite")], values[order.index("ChromeYellow")]
    reference = np.array(json.loads((gen.OUT / "calibrated.json").read_text())["reference_substrate"])
    chromates = json.loads((gen.ROOT / "scripts/pigment_data/otero-chromates.json").read_text())["pigments"]
    tints = {n: chromate(c, white, lead_chromate, reference, gen.spectral_array("CMF")) for n, c in chromates.items()}
    tints["Indian yellow"] = indian_yellow(white)
    out.mkdir(parents=True, exist_ok=True)
    (out / "calibrated10.bin").write_bytes(values.astype("<f4").tobytes())
    (out / "researched10.bin").write_bytes(table.astype("<f4").tobytes())
    (out / "tints10.bin").write_bytes(np.array(list(tints.values())).astype("<f4").tobytes())
    (out / "engine10.json").write_text(json.dumps({
        "order": order, "fitted_samples": ids, "never_fitted": test, "raw_weight": RAW, "smoothness": SMOOTH, "prior": PRIOR,
        "cadmium_edges_nm": edges, "tints": list(tints),
        "sha256": {f: hashlib.sha256((out / f).read_bytes()).hexdigest() for f in ("calibrated10.bin", "researched10.bin", "tints10.bin")},
    }, indent=2) + "\n")
    print((out / "engine10.json").read_text())


if __name__ == "__main__":
    main()
