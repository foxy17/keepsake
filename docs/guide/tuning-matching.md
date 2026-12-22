# Adjust selfie matching

[All guides](../index.md)

Open **Event settings → Matching strictness**. Move the slider left if guests miss photos of themselves. Move it right if they see too many photos of other people. Guests can fine-tune their own results with **Show more** or **Show fewer**.

## Check the matching on your own photos

Start with a few portraits and group shots. Ask someone who appears in them to try a selfie. Check both missed photos and wrong matches, particularly for relatives. Face matching can make mistakes. Use [Hide](hosting-an-event.md#choosing-what-guests-see) for any photo that guests must never receive.

The default threshold is 0.30. See the [sample evaluation](../eval-baseline.md) for the original test results.

## Measure a larger sample

Use the ZIP build on the processing PC for this optional check.

1. **Copy (don't move) a few hundred photos** from the event into a new folder, for example
   `C:\KeepsakeEval\photos`. Mix close-ups, groups and photos with people in the
   background.
2. Ask at least five people in the sample for a selfie. Include relatives who look alike if possible. Save the selfies in `C:\KeepsakeEval\selfies`.
3. In `C:\KeepsakeEval\labels.json`, list every photo each person appears in. If you leave one out, the evaluation counts it as a wrong match.

Save the labels in this format. Use a slash between folders in a photo path. The selfie paths start in the folder containing `labels.json`. Photo paths start in `photos`.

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

After the first model download, open PowerShell in the extracted ZIP folder.

```powershell
.\Keepsake.exe eval folder `
  --photos "C:\KeepsakeEval\photos" `
  --labels "C:\KeepsakeEval\labels.json"
```

Use `--thresholds 0.20:0.60:0.02` to choose the range and step. Add `--provider cpu`, `--provider directml` or `--provider both` to select the engine. Save the results with `--out results.json`.

## Read the results

- `recall+exp` measures the fraction of each person's photos that the search found. A score of 1.000 means it found all of them.
- `false (+exp)` counts wrong matches per person. Check whether the picture was missing from your labels before changing the threshold.

Choose a threshold that finds the photos you expect while keeping wrong matches low. Try **Show more** too. Guests can lower the matching threshold by up to 0.06.

For developer benchmarks, `Keepsake.exe eval lfw --help` lists options for the LFW dataset.
