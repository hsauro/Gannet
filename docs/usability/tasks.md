# Model Calibration - tasks

Thank you for trying the program. We are testing the program, not you: if something is hard, that is what we want to find. Please think aloud as you work, and say what you expect to happen before you click.

The files are in the folder `usability`: models in `models`, data in `data`. Each task starts from a new, empty project (File, New).

---

## Task 1 - A first fit

A compound S1 turns into S2, which is then degraded. The model is `models/two_step.ant`. Someone measured S1 and S2 over 15 minutes: `data/task1_decay.csv`.

1. Find the two rate constants, k1 and k2, that make the model match the data.
2. How sure are you of each value?
3. Save your work as a project.

---

## Task 2 - A dose response and a time course

A receptor R is activated by a ligand L (the model is `models/receptor.ant`; L is the ligand level). There are two experiments:

- `data/task2_dose_response.csv`: the active receptor Rp, measured once it had settled, at seven ligand levels. The file gives the standard deviation of each value.
- `data/task2_time_course_L10.csv`: Rp over time after the ligand was added at level 10.

1. Use both experiments together to find kon, Km and koff.
2. Which of the two experiments contributes more to the fit?
3. Make a report of the fit you could send to a colleague.

---

## Task 3 - Two cell lines

The same dose response was measured in normal cells (wt) and in a knockout (ko): `data/task3_cell_lines.csv`. This time use `models/receptor_measured.ant`: Km and koff were measured in earlier work, so only kon is unknown.

1. The knockout is thought to activate the receptor more slowly. Find kon for the normal cells and for the knockout.
2. Is the difference real, given the uncertainty?

---

## Task 4 - Two labs

Two labs measured the same time course (ligand at level 10): `data/task4_lab_A.csv` and `data/task4_lab_B.csv`. Lab B's instrument is known to be less precise. Use `models/receptor_measured.ant`.

1. Fit kon and koff to both data sets together.
2. How noisy is each lab's data?

---

## Task 5 - Western blots

The time course (ligand at level 10) was measured on two western blots: `data/task5_blots.csv`. Band intensities are in arbitrary units, and each blot was exposed differently. Use `models/receptor_measured.ant`.

1. Find kon.
2. How much brighter is blot 2 than blot 1?

---

## Task 6 - A washout

Ligand was added at level 10 at time 0 and washed out (back to 0) at time 6: `data/task6_washout.csv`. Use `models/receptor_measured.ant`.

1. Find kon and koff.

---

## Task 7 - Cells kept in serum

The cells were kept overnight in a low level of ligand (0.5) and had settled there. At time 0 the ligand was raised to 20: `data/task7_preincubated.csv`. Use `models/receptor_measured.ant`.

1. Find kon and koff.

---

## Task 8 - Can the data tell?

A colleague doubts the measured Km and wants it estimated from a new dose response, `data/task8_high_doses.csv`, which only used high ligand levels. Use `models/receptor_measured.ant`.

1. Estimate kon and Km.
2. What would you tell your colleague about Km?

---

## Task 9 - Sharing with a PEtab user (optional, for those who know PEtab)

1. Export your project from task 2 as a PEtab problem.
2. Start a new project, open the PEtab problem, and fit it. Do you get the same values?
