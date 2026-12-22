# Evaluation baseline

[All guides](index.md) · [Check your own photos](guide/tuning-matching.md)

These results come from a 6 December 2026 test on one PC with the default SCRFD-10G detector and glintr100 ArcFace embedder. The executable was called `photofinder` at the time. Use `Keepsake.exe` in the current Windows ZIP build.

## Machine

| Setting | Value |
|---|---|
| OS | Windows 11 Home (build 26300) |
| CPU | AMD Ryzen 9 9900X, 12 cores / 24 threads |
| RAM | 32 GB |
| GPU | AMD Radeon RX 9070 XT (DirectML adapter 0) |
| Provider actually used | DirectML for the accuracy runs and the default; CPU timed for comparison |

DirectML and CPU agree: `directml_matches_cpu` passes (cosine 0.99982 between the DirectML and
CPU embeddings of the same face; the same face count on `t1.jpg`).

## LFW verification (6000 pairs, DirectML)

`photofinder eval lfw --provider directml`: 6000 pairs scored, 0 skipped. Best accuracy
**0.9955 at 0.26** (the threshold is chosen on the same pairs, so this figure is slightly
optimistic). TAR = same-person pairs accepted, FAR = different-person pairs accepted.

| threshold | TAR | FAR | accuracy |
|---|---|---|---|
| 0.20 | 0.9917 | 0.0023 | 0.9947 |
| 0.22 | 0.9917 | 0.0017 | 0.9950 |
| 0.24 | 0.9910 | 0.0013 | 0.9948 |
| 0.25 | 0.9910 | 0.0003 | 0.9953 |
| 0.26 | 0.9910 | 0.0000 | 0.9955 |
| 0.28 | 0.9910 | 0.0000 | 0.9955 |
| **0.30** | **0.9910** | **0.0000** | **0.9955** |
| 0.32 | 0.9907 | 0.0000 | 0.9953 |
| 0.35 | 0.9900 | 0.0000 | 0.9950 |
| 0.40 | 0.9880 | 0.0000 | 0.9940 |
| 0.45 | 0.9840 | 0.0000 | 0.9920 |
| 0.50 | 0.9703 | 0.0000 | 0.9852 |
| 0.55 | 0.9433 | 0.0000 | 0.9717 |
| 0.60 | 0.8780 | 0.0000 | 0.9390 |

None of the 3000 different-person pairs scores 0.26 or more. Zero out of 3000 does not mean
zero in general: it only says the false-accept rate per comparison is probably below about
0.1% (1 in 1000). Above 0.26, raising the threshold only loses same-person pairs on this
set: 0.9% are missed at 0.30, 1.2% at 0.40, 1.6% at 0.45, 3% at 0.50.

## Sample event (293 photos, 357 faces, 8 people)

`photofinder eval folder --provider both` on `assets/sample-event` (24 labelled photos per
person, 100 one-photo distractors, one group photo). DirectML embeddings. Recall is the mean
share of each person's labelled photos found; false matches are wrong photos per person.

| threshold | recall | recall + expansion | false matches | false (+ expansion) |
|---|---|---|---|---|
| 0.20 | 1.000 | 1.000 | 1.25 | 1.62 |
| 0.22 | 1.000 | 1.000 | 0.25 | 0.38 |
| 0.24 | 1.000 | 1.000 | 0.00 | 0.00 |
| 0.26 – 0.58 | 1.000 | 1.000 | 0.00 | 0.00 |
| 0.60 | 0.990 | 1.000 | 0.00 | 0.00 |

The sample event cannot tell 0.24 and 0.58 apart: every value in that range finds every
labelled photo and no wrong ones. With 357 faces it is far too small to show how many wrong
photos a real event gives (see "What these numbers do not show" below).

## Speed per photo (single engine, `eval folder` speed rows)

One engine using all cores for ONNX Runtime, photos processed one at a time.

| dataset | provider | photos | faces | decode ms | detect ms | embed ms / face | photos/s |
|---|---|---|---|---|---|---|---|
| sample event (LFW, 250 px) | CPU | 100 | 124 | 1.3 | 6.8 | 24.9 | 25.7 |
| sample event (LFW, 250 px) | DirectML | 100 | 124 | 0.4 | 4.9 | 7.6 | 67.5 |
| 6000 × 4000 test photos | CPU | 12 | 182 | 96.8 | 283.9 | 12.8 | 1.74 |
| 6000 × 4000 test photos | DirectML | 12 | 181 | 90.4 | 166.3 | 3.0 | 3.31 |

The 6000 × 4000 (24 MP) test photos were made for this measurement from the sample images:
the `t1.jpg` group photo scaled to fill, 3 × 2 and 6 × 4 grids of LFW portraits, with
sensor-like noise added and saved as JPEG quality 92 (about 5.5 MB each, 2 to 24 faces each,
15 on average).

## Indexing throughput through the dashboard

Fresh data folder per run; `index_threads` and `use_directml` set in Settings, app restarted,
event created, indexing started, timed until `done` by polling the index status API.

| index_threads | DirectML, sample event (293) | DirectML, 60 × 24 MP | CPU, sample event (293) | CPU, 60 × 24 MP |
|---|---|---|---|---|
| 4 | 95.5 photos/s | 8.84 photos/s | 20.7 photos/s | 1.33 photos/s |
| 8 | 104.9 | 14.49 | 28.4 | 2.29 |
| **12** | 96.8 | **16.16** | 29.9 | 2.54 |
| 16 | 96.9 | 15.41 | 31.0 | 2.74 |

The sample event finishes in about 3 s on DirectML at any setting, so its figures are
dominated by start-up and polling. The 24 MP runs are the ones to compare.

**Estimated time for a 10,000-photo event of 24 MP photos on this machine:**
DirectML with 12 threads, about **10 minutes** (10,000 / 16.2 photos/s). CPU only, about
**61 minutes** with 16 threads and 66 minutes with 12. The test photos average 15 faces; real
event photos usually have fewer, which makes the embedding step cheaper, but real camera JPEGs
are larger (8 to 12 MB) and decode more slowly. Treat these as estimates.

## Selfie search latency

Ten searches per configuration (two guest sessions of five, because of the six-per-minute
limit), each timed from the upload until the guest's match list arrived (upload, queue,
detection on the selfie, embedding, search, `GET /photo-ids?scope=mine`), against the indexed
sample event.

| provider, index_threads | median | slowest |
|---|---|---|
| DirectML, 4 / 8 / 12 / 16 | 165 ms | 175 ms |
| CPU, 4 | 257 ms | 261 ms |
| CPU, 8 / 12 / 16 | 168 ms | 245 ms |

Every search is well under the 1 s target. The real end-to-end test
(`crates/photofinder/tests/real_e2e.rs`) measured 265 ms for its single search, including
its first use of the models.

## Defaults chosen

- **`DEFAULT_MATCH_THRESHOLD` = 0.30** (was 0.40). The plan's rule ("the highest threshold in
  0.30 to 0.45 whose sample-event recall with expansion is at least 0.97") would pick 0.45,
  but only because the sample event cannot separate 0.24 to 0.58. The spec says a guest
  missing their own photos is worse than a stray extra one, so the looser end of the safe
  range is used instead:
  - no wrong photos on the 357-face sample event from 0.24 up, and no different-person LFW
    pair accepted from 0.26 up (out of 3000);
  - LFW misses 0.9% of same-person pairs at 0.30 against 1.6% at 0.45;
  - a guest's "show more" lowers the threshold by 0.03 per step, at most two steps, so the
    loosest a guest can reach is 0.24, the lowest value that gave no wrong photos on the
    sample event.
  These are small tests. They do not show that 0.30 gives no wrong photos at a real event.
  New events get 0.30. Events created before this change keep their saved threshold.
- **`use_directml` = true on Windows** (unchanged). `directml_matches_cpu` passes, and
  DirectML beats the CPU at every setting: 6.4× the CPU's photos/s on 24 MP photos at the
  defaults (16.2 against 2.5 at 12 threads). When DirectML cannot load, the app falls back to
  the CPU by itself. Linux and Docker builds have no DirectML and use the CPU.
- **`index_threads` default = `clamp(cores / 2, 1, 16)`** (was `clamp(cores - 2, 1, 8)`),
  where `cores` is the number of logical cores. On this 24-thread CPU that is 12, the fastest
  setting measured with DirectML. On the CPU provider, 12 threads runs within 8% of 16. The
  cap of 16 bounds memory, because each worker holds one decoded photo (72 MB for 24 MP).

## What these numbers do not show

The tests above are small: 3000 different-person pairs on LFW and one 357-face sample event.
A real event is a different problem:

- **Scale.** A selfie search compares the guest's face with every face in the event, often
  20,000 to 60,000 of them, many small (40 to 80 px) faces in the background. Even a
  false-accept rate of 0.01% to 0.1% per comparison, which these tests cannot rule out, means
  roughly 2 to 25 wrong photos per guest on a 25,000-face event at the default, and more at
  the 0.24 "show more" floor.
- **Relatives.** Engagement and wedding guests are often siblings, parents and cousins of each
  other, the hardest case for any face model. Neither LFW nor the sample event tests it.
- **Photo conditions.** LFW images are 250 px, cropped around the face and mostly well lit.
  Real faces vary more: profiles, distance, low light, sunglasses.

Results are sorted best match first, so wrong photos tend to come last in a guest's list.
With **All photos** turned off, "Only your own photos are shared" is only as tight as the
"show more" floor (0.24 at the default strictness), so guests may still see some photos of
other people.

**Before the event, run `Keepsake.exe eval folder` on a few hundred of your own photos**, with
5 or more labelled people including at least two relatives (siblings, or a parent and child).
[Check the matching on your own photos](guide/tuning-matching.md#check-the-matching-on-your-own-photos)
gives the exact steps. Set the event's **Matching strictness** from that table: the highest
value whose recall you are happy with. If wrong people show up during the event, raise it a little.
