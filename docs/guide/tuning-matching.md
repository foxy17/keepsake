# Tuning the matching

← Back to [Keepsake](../../README.md)

Each event has a **Matching strictness** slider (event **Settings** tab). Move it left if
guests miss photos they are in; move it right if they see photos of other people. Guests can
also nudge it a little themselves with "show more / fewer".

## Check the matching on your own photos

**Do this before you send the link.** The default strictness (0.30) was chosen on small
tests: 3000 pairs of faces from a public dataset and a sample event of 357 faces, where it
returned no wrong photos. That does not mean a real event gets none. A guest's selfie is
compared with every face in your event, often tens of thousands, and engagement guests are
often relatives who look alike. Expect a few wrong photos at the end of some guests' lists,
more on a big event and when a guest taps "show more". With **All photos** off, this also
decides how strictly guests are kept to their own photos. Only a test on your own photos
tells you how many to expect. Details: [docs/eval-baseline.md](../eval-baseline.md).

The built-in check measures, for a range of strictness values, how many of each person's
photos are found and how many wrong photos come back. It takes about an hour, most of it
labelling.

1. **Copy (don't move) a few hundred photos** from the event into a new folder, for example
   `C:\KeepsakeEval\photos`. Mix close-ups, groups and photos with people in the
   background.
2. **Pick 5 or more people** who appear in those photos, **including at least two relatives**
   (siblings, or a parent and child): look-alikes are where wrong matches come from. Take a
   phone selfie of each, the way guests will, and put them in `C:\KeepsakeEval\selfies`.
3. **List every photo each person is in**, in `C:\KeepsakeEval\labels.json`. Be thorough:
   a photo you forget to list counts as a wrong match in the results.

   ```json
   {
     "people": [
       { "name": "Priya", "selfie": "selfies/priya.jpg",
         "photos": ["ceremony/IMG_0012.jpg", "party/IMG_0450.jpg"] },
       { "name": "Sam", "selfie": "selfies/sam.jpg",
         "photos": ["ceremony/IMG_0013.jpg"] }
     ]
   }
   ```

   Selfie paths are relative to the folder `labels.json` is in. Photo paths are relative to
   the photo folder (`C:\KeepsakeEval\photos` here), with `/` between folders.
4. Open a terminal in the Keepsake folder (type `cmd` in the File Explorer address bar
   and press Enter) and run (Keepsake must have downloaded its models once):

   ```
   photofinder.exe eval folder --photos "C:\KeepsakeEval\photos" --labels "C:\KeepsakeEval\labels.json"
   ```

   Options: `--thresholds 0.20:0.60:0.02` (the values to try), `--provider cpu|directml|both`
   (which engine to time, default both), `--out results.json` (also save the numbers).
5. Read the table. `recall+exp` is the share of each person's photos that guests actually
   get (1.000 = all of them); `false (+exp)` is how many wrong photos come back per person.
   If a strictness value shows wrong photos, check whether they are really wrong or just
   missing from `labels.json`.
6. Choose the highest threshold that still has a recall you are happy with, and set the
   event's **Matching strictness** slider to it. Missing photos annoys guests more than a
   few extra ones. Remember that "show more" lets a guest go 0.06 below the slider, and that
   a full event has many more faces than your test folder, so leave some margin.

`photofinder.exe eval lfw …` runs the same check on the public LFW face dataset; it is a
sanity check for developers.
