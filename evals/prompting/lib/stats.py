"""The small amount of statistics these evals need."""
from collections import Counter
from math import log2, sqrt
import random


def rate(outcomes):
    """Share of true outcomes, ignoring None, with a 95% Wilson interval."""
    seen = [bool(outcome) for outcome in outcomes if outcome is not None]
    n, hits = len(seen), sum(seen)
    if not n:
        return {"n": 0, "rate": None, "low": None, "high": None}
    p, z = hits / n, 1.96
    middle, spread = p + z * z / (2 * n), z * sqrt(p * (1 - p) / n + z * z / (4 * n * n))
    scale = 1 + z * z / n
    return {"n": n, "rate": p, "low": max(0.0, (middle - spread) / scale), "high": min(1.0, (middle + spread) / scale)}


def entropy(labels):
    """Shannon entropy in bits."""
    counts, n = Counter(labels).values(), len(labels)
    return sum(-count / n * log2(count / n) for count in counts)


def evenness(labels, categories):
    """Entropy over the most this many labels could reach: 1 is spread as widely as possible."""
    most = log2(min(len(labels), categories)) if labels and categories > 1 else 0
    return entropy(labels) / most if most else 0.0


def collision(labels):
    """The chance that two different draws share a label."""
    n = len(labels)
    return sum(count * (count - 1) for count in Counter(labels).values()) / (n * (n - 1)) if n > 1 else 0.0


def bootstrap(values, statistic, draws=2000, seed=0):
    """A 95% percentile interval for a statistic of a list."""
    rng = random.Random(seed)
    found = sorted(statistic(rng.choices(values, k=len(values))) for _ in range(draws))
    return found[int(0.025 * draws)], found[int(0.975 * draws) - 1]


def permutation(a, b, statistic, draws=2000, seed=0):
    """Two-sided p-value for statistic(b) - statistic(a) if the arm made no difference."""
    rng, pool = random.Random(seed), [*a, *b]
    gap = abs(statistic(b) - statistic(a))
    extreme = 0
    for _ in range(draws):
        rng.shuffle(pool)
        extreme += abs(statistic(pool[len(a):]) - statistic(pool[:len(a)])) >= gap - 1e-12
    return (extreme + 1) / (draws + 1)
