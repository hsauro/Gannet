# Compare two models of the same data

**Run it in the app:** press Ctrl+K and choose "I want to: compare two models of the same data". A guide strip
appears under the top bar. It shows the steps below, marks each one as it is done, and has a button that does
the current step. You can also do any step by hand; the guide notices.

## When to use this

You have fitted a model and wonder whether a different one would explain the data as well or better. Two kinds
of question fit here:

- **Is this step needed?** Make a *variant*: the same model with one change, such as a rate constant fixed (at
  0 it switches its reaction off) or a reaction removed. If the simpler model does as well, the data do not
  need the step.
- **Which mechanism?** Write a *model of its own*: a different mechanism in Antimony, starting from a copy of
  the main model.

Both models are fitted to the same data, so their fits can be compared fairly.

## The steps

1. **Model and data.** Load your model and data as usual (Setup, steps 1 to 3). To try the guide first, press
   "Use the example": the example time course, a two-step decay S1 -> S2 -> (degraded).
2. **What to estimate.** Tick the parameters to estimate, or press Suggest. The second model follows these
   ticks by name.
3. **Open Alternatives.** The screen for comparing models. The main model stays as it is in Setup.
4. **Second model.** Press "Make a variant" and add one change in the middle column (+ Fix a parameter, or
   + Remove a reaction). For the example, fix k1 at 1.
5. **Fit both.** Fit all fits the main model and the second model, several starts each.
6. **Read the verdict.** The sentence in bold says which model the data support, and how strongly. In the
   table:
   - **Delta** is each model's AICc above the best model's. Under 2: no real difference. Over 10: decisive.
   - **Weight** is each model's share of the support.
   - **Nested models**: when one model is the other with something taken away, a likelihood-ratio test asks
     whether the extra freedom fits better than chance would.

   Then press "Bootstrap the choice". The data are resampled and both models refitted many times; the share
   of resamples each model wins says how stable the choice is.
7. **Keep a record.** "Save comparison report..." writes an HTML page with the verdict, the table, both fits
   and both models.

## What the example shows

With k1 fixed at 1 the variant cannot follow the fast fall of S1 (the true k1 is about 0.4). The verdict is
decisive for the main model (Delta over 100), the likelihood-ratio test gives p < 0.001, and the main model wins
every resample. Try fixing k2 at its fitted value (about 0.25) instead: the two models now fit equally well, and
the simpler one wins because it estimates one value fewer.

## Going further

- Add a third model; every included model is compared at once.
- **Ensemble prediction** (beside Fits) predicts a run with every model, averaged by their weights. Use it when
  no model wins clearly.
- **Search over switches...** tries combinations of switches for you and finds the one the data support best.
