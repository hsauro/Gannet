# Facilitator notes - M5 usability round

Not for participants. The participant sheet is `tasks.md`; the files are made by `generate.py` (seeded, so they
are the same every time). `crates/calib-core/tests/usability.rs` sets every task up as a participant should and
checks the answers below (`cargo test -p calib-core --test usability -- --nocapture` prints them).

## Running a session

- 5 to 8 participants, one at a time, about 60 minutes: tasks 1 to 3 for everyone, then as many of 4 to 8 as time
  allows. Task 9 only for PEtab users.
- Start each participant on a fresh install (or delete the app's saved window state) so panel sizes are the defaults.
- Ask them to think aloud. Do not help unless they are stuck for more than 3 minutes; then note what you said.
- Per task, note: time taken, whether they finished, where they hesitated, every wrong click, and what they said.

## The data and the expected answers

All receptor data were simulated with kon = 2, Km = 5, koff = 0.5; the decay data with k1 = 0.4, k2 = 0.25.

| Task | What has to happen in the program | Expected answer (fit) |
|---|---|---|
| 1 First fit | Open model, import data, Fit, tick k1 and k2 (or Suggest), Run | k1 = 0.39, k2 = 0.25, both well determined |
| 2 Dose + time course | Import both files; set L = 10 under Conditions for the time course; Suggest or tick kon, Km, koff | kon = 1.91, Km = 4.2, koff = 0.54; the time course carries about 80% of the error |
| 3 Cell lines | `line` becomes a Group; under "ko" add kon, unknown - estimate it; tick kon only (Km, koff measured) | kon (wt) = 1.89, kon (ko) = 0.78, both well determined; the intervals do not overlap |
| 4 Two labs | Set L = 10 for both data sets; tick "its own, separate from other data sets" on lab B's Errors line | kon = 2.0, koff = 0.51; error of lab A 0.025, of lab B 0.09 |
| 5 Blots | Set L = 10; band is Rp "times a scale factor", Scale "one scale factor per blot"; tick kon | kon = 1.74; scale blot1 = 894, blot2 = 1456 (blot 2 is 1.6 times brighter) |
| 6 Washout | Set L = 10; "Something changes during the run": at time 6, L becomes 0 | kon = 1.93, koff = 0.48 |
| 7 Serum | Set L = 20; "Before each run, the system is at rest under other conditions": L = 0.5 | kon = 1.86, koff = 0.49 |
| 8 High doses | Tick kon and Km | kon = 1.98 well determined; Km = 3.5, poorly determined (0.2 to 63). With "Check with profiles": "upper limit only", Km below about 15 but any smaller value fits as well. Tell the colleague: the data cannot fix Km; keep the measured value, or measure at low doses |
| 9 PEtab | File, Export PEtab (pick a folder); File, New (Don't save); File, Import PEtab (problem.yaml); Run | the same values as task 2 (checked: identical to the last digit), and the same data sets and column, named as before (a data set name loses its punctuation: "Time course, L = 10" comes back as "Time course L 10") |

## What to watch for

- Task 1: do they find the Fit tab, and do they tick parameters before Run (if not, the "Choose what to estimate
  first" box offers "Suggest and run")?
- Task 2: the time course must have L = 10 set. The program warns ("L is not set here, though ... varies it ... Its
  name suggests L = 10") in Setup and at the top of the Results tab. Do they see and act on it?
- Task 3: do they understand "Column line separates runs" and find "unknown - estimate it"? If they press Suggest it
  ticks koff and Km and leaves kon out, with the reason (steady-state data fix only kon/koff). Does that help or
  confuse?
- Task 4: is "its own, separate from other data sets" found without help?
- Task 5: is "times a scale factor" understood, and "one scale factor per blot" found?
- Task 6: is "Something changes during the run" found?
- Task 7: is "at rest under other conditions" found and understood?
- Task 8: do they read "poorly determined" as "the data cannot tell"? Do they look at the profiles?

## Between tasks

File, New asks "Save changes?" when the project has unsaved work (it will, after every task). Tell participants
before they start: Save for task 1 (it asks them to), Don't save after the others.

## Walkthrough before the sessions (2026-12-05)

Tasks 1, 2, 3, 5 and 6 were walked through on screen as a novice would (with the driver script); 4, 7, 8 were
set up and fitted without the screens only (tests); 9 was not tried.

Found and fixed:

1. A data set that did not set the dose another data set varies ran silently at the model's L = 0, and Suggest then
   ticked L itself. Now: a warning naming the quantity and the value the data set's name suggests, repeated on the
   Results tab; Suggest never ticks a quantity an input column sets or every run sets.
2. Suggest ticked parameters the data cannot tell apart (kon and koff from steady-state data), which then came out
   "not determined" with no hint. Now it leaves such a parameter unticked and says why in one sentence.
3. Suggest ticked nothing for blot data (scale factors at 1, data in the hundreds). Scale factors now start at the
   ratio of the data to the model, and the preview shows the model on top of the data from the start.
4. Run with only scale factors (ticked by default) fitted only the scale factors. Now it asks first, with "Suggest
   and run" and "Run anyway".
5. The Fit tab's parameter grid had room for one row (none after a Suggest note). The grid now takes most of the
   height before the first fit, the filter sits on the button row, and the grid keeps at least 4 rows.
6. With one data set there was no Conditions line, so L = 10 could only be set by editing the model. It is always
   shown now; "Change..." opens with a row ready.
7. Data imported before the model had its roles guessed without the model's names (the dose column L became the
   time). Roles still all guessed are guessed again when the model arrives.
8. "Fix the red items in Setup" named nothing red. The header now says what to fix and in which step.
9. A quantity picked for a condition started at 0, not at the model's value. A new change during a run starts from
   the data set's condition (the usual washout).
10. "Suggest for me" only ticked; it is now "Suggest and run". The results line counts parameters and error levels
    apart, as the header does.
11. The model stuck at 0 under clearly non-zero data is now flagged ("Was something different in this experiment?").
12. The data preview splits groups by colour and draws doses on a log axis, as the fit plot does.

The six minor items left after the walkthrough were fixed next:

13. Closing the window, New, Open, an example or Import PEtab with unsaved changes asks "Save changes?" (Save,
    Don't save, Cancel).
14. Number boxes in Setup show plain numbers (0, 10, 0.5), and a condition value is taken when typing ends.
15. "Save report..." sits beside the statistics cards, the results get a little more of the height after a fit, and
    Suggest's note moved from over the grid to the top of the Results tab, so the grid keeps its rows.
16. The Conditions line lists only the conditions (the grouping has its own line).
17. The error of a scaled column or an expression is named after the column ("error of band").
18. An unfinished condition row is an amber note and is left out, so the preview keeps drawing meanwhile.

## Walkthrough of tasks 4, 7, 8 and 9 (2026-12-05, after the fixes above)

All four can be done on the screens and give the expected answers (above). What to watch for:

- Task 4: the "model stays at 0" warning over the preview leads to Conditions for each lab; L = 10 has to be set
  twice, and lab B then reads "same as task4_lab_A". After the fit the error share reads 50% / 50%: correct, as
  each lab has its own error level, but it may be read as "both labs count equally". Note how they read it.
- Task 7: with no condition set, the "Before each run" line is not shown; it appears once L = 20 is set, with
  "is at rest under other conditions (for example serum-starved)" among its choices. The model curve starting at 0
  under a first data point of 0.27 is the visible hint; does the participant connect the two?
- Task 8: see the answer above; "poorly determined" changes to "upper limit only" once profiles are checked.
- Task 9: the round trip keeps every value, but not the names: the data sets come back as "L dose response, steady
  state" and "c5", the column as "obs_Rp__sd", and the header counts 2 measured quantities instead of 1. The export
  did not write PEtab's optional names (observableName, datasetId). Fixed: the export writes them and the import
  reads them, so the data sets, columns and the count of measured quantities come back as they were.
