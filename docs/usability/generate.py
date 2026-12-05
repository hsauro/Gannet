"""Make the models and data files for the M5 usability tasks.

Run from this folder:  python generate.py
Every file is simulated from known parameter values with seeded noise, so a run gives the same files.
The true values are listed in facilitator-notes.md.
"""
import os
import numpy as np
from scipy.integrate import solve_ivp

HERE = os.path.dirname(os.path.abspath(__file__))
os.makedirs(os.path.join(HERE, "models"), exist_ok=True)
os.makedirs(os.path.join(HERE, "data"), exist_ok=True)

TWO_STEP = """// Two-step decay: S1 -> S2 -> (degraded)
model two_step
    compartment C = 1
    species S1 in C, S2 in C
    J1: S1 -> S2; k1*S1
    J2: S2 -> ; k2*S2
    S1 = 10; S2 = 0
    k1 = 1; k2 = 1
end
"""

RECEPTOR = """// A receptor R activated by a ligand L (a parameter: the ligand level)
model receptor
    compartment C = 1
    species R in C, Rp in C
    J1: R -> Rp; kon*L/(Km + L)*R
    J2: Rp -> R; koff*Rp
    R = 1; Rp = 0
    L = 0
    kon = 1; Km = 1; koff = 1
end
"""

RECEPTOR_KNOWN = """// A receptor R activated by a ligand L (a parameter: the ligand level).
// Km and koff were measured in earlier experiments; kon is not known.
model receptor
    compartment C = 1
    species R in C, Rp in C
    J1: R -> Rp; kon*L/(Km + L)*R
    J2: Rp -> R; koff*Rp
    R = 1; Rp = 0
    L = 0
    kon = 1
    Km = 5      // measured
    koff = 0.5  // measured
end
"""

TRUE = dict(k1=0.4, k2=0.25, kon=2.0, Km=5.0, koff=0.5)


def write(name, text):
    with open(os.path.join(HERE, name), "w", newline="\n") as f:
        f.write(text)


def table(name, header, rows):
    lines = [",".join(header)] + [",".join(f"{v:.4g}" if isinstance(v, float) else str(v) for v in r) for r in rows]
    write(os.path.join("data", name), "\n".join(lines) + "\n")


def receptor_rp(times, levels, rp0=0.0, kon=TRUE["kon"], km=TRUE["Km"], koff=TRUE["koff"]):
    """Rp over time when L follows `levels`: a list of (from_time, L), the first at time 0."""
    out, rp, t0 = [], rp0, 0.0
    bounds = [lv[0] for lv in levels[1:]] + [max(times) + 1.0]
    for (start, level), end in zip(levels, bounds):
        a = kon * level / (km + level)
        f = lambda t, y: [a * (1.0 - y[0]) - koff * y[0]]
        ts = [t for t in times if start <= t < end]
        sol = solve_ivp(f, (start, end), [rp], t_eval=ts or None, rtol=1e-10, atol=1e-12)
        out += list(sol.y[0][: len(ts)]) if ts else []
        rp = solve_ivp(f, (start, end), [rp], rtol=1e-10, atol=1e-12).y[0][-1]
    return np.array(out)


def steady(level, kon=TRUE["kon"], km=TRUE["Km"], koff=TRUE["koff"]):
    a = kon * level / (km + level)
    return a / (a + koff)


rng = np.random.default_rng(20261205)
write("models/two_step.ant", TWO_STEP)
write("models/receptor.ant", RECEPTOR)
write("models/receptor_measured.ant", RECEPTOR_KNOWN)

# Task 1: one time course of S1 and S2
t1 = [0, 0.5, 1, 1.5, 2, 3, 4, 5, 6, 8, 10, 12, 15]
k1, k2 = TRUE["k1"], TRUE["k2"]
s1 = [10 * np.exp(-k1 * t) for t in t1]
s2 = [10 * k1 / (k2 - k1) * (np.exp(-k1 * t) - np.exp(-k2 * t)) for t in t1]
table("task1_decay.csv", ["time", "S1", "S2"],
      [(float(t), float(a + 0.2 * rng.normal()), float(b + 0.2 * rng.normal())) for t, a, b in zip(t1, s1, s2)])

# Task 2: dose response at steady state (with SDs), and a time course after L = 10
doses = [0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0]
table("task2_dose_response.csv", ["L", "Rp", "Rp_sd"],
      [(d, float(steady(d) + 0.02 * rng.normal()), 0.02) for d in doses])
t2 = [0, 0.25, 0.5, 1, 1.5, 2, 3, 4, 6, 8, 12]
table("task2_time_course_L10.csv", ["time", "Rp"],
      [(float(t), float(v + 0.03 * rng.normal())) for t, v in zip(t2, receptor_rp(t2, [(0, 10.0)]))])

# Task 3: dose responses in two cell lines; the knockout activates more slowly (kon 0.8)
rows = [(d, "wt", float(steady(d) + 0.02 * rng.normal())) for d in doses]
rows += [(d, "ko", float(steady(d, kon=0.8) + 0.02 * rng.normal())) for d in doses]
table("task3_cell_lines.csv", ["L", "line", "Rp"], rows)

# Task 4: one time course (L = 10) measured by two labs; lab B is noisier
rp4 = receptor_rp(t2, [(0, 10.0)])
table("task4_lab_A.csv", ["time", "Rp"], [(float(t), float(v + 0.02 * rng.normal())) for t, v in zip(t2, rp4)])
table("task4_lab_B.csv", ["time", "Rp"], [(float(t), float(v + 0.10 * rng.normal())) for t, v in zip(t2, rp4)])

# Task 5: western blots of the L = 10 time course, in arbitrary units; each blot has its own scale
t5 = [0, 0.5, 1, 2, 4, 8, 12]
rp5 = receptor_rp(t5, [(0, 10.0)])
rows = []
for blot, scale in [("blot1", 850.0), ("blot2", 1400.0)]:
    rows += [(float(t), blot, float(scale * v * (1 + 0.05 * rng.normal()) + 10 * rng.normal())) for t, v in zip(t5, rp5)]
table("task5_blots.csv", ["time", "blot", "band"], rows)

# Task 6: ligand added at time 0 (L = 10), washed out at time 6 (L = 0)
t6 = [0, 0.5, 1, 2, 3, 4, 6, 6.5, 7, 8, 9, 10, 12, 15]
table("task6_washout.csv", ["time", "Rp"],
      [(float(t), float(v + 0.02 * rng.normal())) for t, v in zip(t6, receptor_rp(t6, [(0, 10.0), (6, 0.0)]))])

# Task 7: cells kept overnight in L = 0.5, then L = 20 at time 0
t7 = [0, 0.25, 0.5, 1, 1.5, 2, 3, 4, 6, 8]
table("task7_preincubated.csv", ["time", "Rp"],
      [(float(t), float(v + 0.02 * rng.normal())) for t, v in zip(t7, receptor_rp(t7, [(0, 20.0)], rp0=steady(0.5)))])

# Task 8: a dose response at high doses only (L >> Km): Km cannot be told from the data
hi = [30.0, 60.0, 100.0, 300.0, 1000.0]
table("task8_high_doses.csv", ["L", "Rp", "Rp_sd"], [(d, float(steady(d) + 0.02 * rng.normal()), 0.02) for d in hi])

print("wrote models/ and data/ in", HERE)
