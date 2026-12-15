"""Make the linear-chain example for Gannet, the model calibration app: a model file and a noisy data file.

    $Xo -> S1 -> S2 -> S3 -> $X1, every step reversible mass action (8 rate constants).
    Xo = 10 and X1 = 5 are held fixed (boundary species); S1, S2 and S3 start at 0 and rise to a steady state.

Four data files, all with the same seed (the same noise pattern, scaled):
    linear_chain_low_noise.csv   sd 0.05  every parameter tight; the 95% band is thinner than the curves' lines
    linear_chain.csv             sd 0.1   every parameter determined
    linear_chain_noisy.csv       sd 0.25  k2 open below
    linear_chain_high_noise.csv  sd 0.5   k2 and k6 open below; wide bands; bootstrap clouds spread over decades
The low and high noise pair is for showing what noise does to the bands and the bootstrap plots.
Run from this folder:  python make_linear_chain.py
The data are simulated from TRUE with seeded normal noise, so a run gives the same files. The model file starts
every rate constant at 1, so a fit has something to find.

Design: X1 = 5 makes the last reverse flux, k8*X1, large enough for the data to determine k8 (with X1 = 1 it is
0.3 against about 7 forward, and k8 is barely determined; with X1 = 0 it cannot be estimated at all). Noise sd 0.1
is 1 to 2% of the steady levels: all 8 profile intervals are then closed. With sd 0.25, k2 and k6 become open on one
side. The seed (7) was picked so that every 95% profile interval contains its true value; another seed may leave one
just outside, as 95% intervals sometimes do.
"""
import os
import numpy as np
from scipy.integrate import solve_ivp

HERE = os.path.dirname(os.path.abspath(__file__))
TRUE = dict(k1=1.0, k2=0.5, k3=2.0, k4=0.6, k5=1.2, k6=0.4, k7=0.8, k8=0.3)
XO, X1 = 10.0, 5.0
NOISE_SD = 0.1  
NOISY_SD = 0.25  # linear_chain_noisy.csv: the same data, noise 2.5 times larger
DATA = [('linear_chain_low_noise.csv', 0.05), ('linear_chain.csv', NOISE_SD), ('linear_chain_noisy.csv', NOISY_SD),
        ('linear_chain_high_noise.csv', 0.5)]         # normal, the same for every measurement
TIMES = [0, 0.25, 0.5, 0.75, 1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10, 12, 15, 20]

MODEL = """// Linear chain: $Xo -> S1 -> S2 -> S3 -> $X1, every step reversible (mass action)
// Xo and X1 are held fixed (boundary species, the $ sign); S1, S2 and S3 start at 0.
model linear_chain
    compartment C = 1
    species $Xo in C, S1 in C, S2 in C, S3 in C, $X1 in C
    J1: $Xo -> S1; k1*Xo - k2*S1
    J2: S1 -> S2;  k3*S1 - k4*S2
    J3: S2 -> S3;  k5*S2 - k6*S3
    J4: S3 -> $X1; k7*S3 - k8*X1
    Xo = 10; X1 = 5
    S1 = 0; S2 = 0; S3 = 0
    k1 = 1; k2 = 1; k3 = 1; k4 = 1
    k5 = 1; k6 = 1; k7 = 1; k8 = 1
end
"""


def rhs(t, y, k):
    s1, s2, s3 = y
    j1 = k['k1'] * XO - k['k2'] * s1
    j2 = k['k3'] * s1 - k['k4'] * s2
    j3 = k['k5'] * s2 - k['k6'] * s3
    j4 = k['k7'] * s3 - k['k8'] * X1
    return [j1 - j2, j2 - j3, j3 - j4]


def simulate(k, times):
    sol = solve_ivp(rhs, (0, max(times)), [0.0, 0.0, 0.0], args=(k,), t_eval=times, rtol=1e-10, atol=1e-12)
    return sol.y


if __name__ == '__main__':
    y = simulate(TRUE, TIMES)
    with open(os.path.join(HERE, 'linear_chain.ant'), 'w', newline='\n') as f:
        f.write(MODEL)
    for name, sd in DATA:
        rng = np.random.default_rng(7)
        noisy = y + sd * rng.standard_normal(y.shape)
        with open(os.path.join(HERE, name), 'w', newline='\n') as f:
            f.write('time,S1,S2,S3\n')
            for t, a, b, c in zip(TIMES, *noisy):
                f.write(f'{t:g},{a:.4g},{b:.4g},{c:.4g}\n')
    print('true trajectories:')
    for t, a, b, c in zip(TIMES, *y):
        print(f'  t={t:5g}  S1={a:7.3f}  S2={b:7.3f}  S3={c:7.3f}')
    print('wrote linear_chain.ant and ' + ', '.join(n for n, _ in DATA))
