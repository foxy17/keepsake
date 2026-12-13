# Photo analysis and cleanup

← Back to [Keepsake](../../README.md)

Contents:

- [Photo analysis](#photo-analysis)
- [Tidying similar and bad shots](#tidying-similar-and-bad-shots)

## Photo analysis

While indexing, Keepsake also notes when each photo was taken, how sharp each face is, which
way it is turned, and which photos are near copies of each other taken seconds apart (a
"burst"). Photos without a capture time from the camera (EXIF), such as downloads and
messaging-app images, use the file's time instead, and count as a burst only when they are
near-exact copies. In the **Photos** tab, **Show** has two more choices, **In a burst** and
**Hidden**, and each thumbnail has an **Analysis** button. It shows the photo with a box on
every face (solid for the people the photo is of, dashed for faces in the background), a row
of measurements per face, and the photo's burst, with its best frame marked "Best". What guests
see of bursts and weak shots is up to you: see [Tidying similar and bad shots](#tidying-similar-and-bad-shots).

**Extra photo analysis** (under **Settings**, off by default) adds three small models that
tell whether eyes are open or closed, how usable each face is, and how much each person is
smiling. Turning it on downloads them once (28 MB) into the `data` folder; the switch then
reads "On". They run on the CPU, alongside the face models. Without them the eye, quality and
smile columns read "not measured", and everything else still works.
A big smile narrows the eyes, so a broadly smiling face with narrow eyes reads "Can't tell"
rather than "Closed".

- **Photos indexed before** this version of Keepsake are not analysed, and photos indexed
  before you turned the extra models on lack the eye, quality and smile readings. Open the
  event's **Indexing** tab and click **Analyse photos**.
  It checks photos missing analysis or newly enabled readings. Zero analysed can mean
  everything is current. It works without changing them or the faces already found. Guests
  can keep using the gallery while it runs.
- In the event's **Event settings** tab, **Background faces** sets how small a face must be,
  compared with the largest face in the photo, to count as background. **Cleanup strictness**
  sets how alike photos must be to form a burst, and how much worse than the best frame a
  shot must be to be marked hidden.
- **The thresholds are untuned defaults.** They come from published research, not from
  wedding photos. Check a few photos with the **Analysis** button before relying on them.

## Tidying similar and bad shots

The **Cleanup** setting, in the **Photo analysis** card of **Event settings**, decides what
guests see of bursts and weak shots:

- **Off:** every shared photo shows on its own.
- **Collapse similar shots** (the default): a burst shows as one tile, its best frame, with a
  "+2 similar" button that opens the other frames in place.
- **Collapse and hide bad shots:** as above, and in All photos and on person and family links
  the weak shots are hidden. A frame of a burst is hidden when someone the photo is of has
  closed eyes or a badly blurred face and it scores well below the best frame. A photo on its
  own is hidden only when every face it is of is badly blurred. A burst never disappears whole.

Guests can turn **Group similar photos** off and back on when grouping is enabled.
Their browser remembers the choice. Hidden shots stay hidden.

**Best shots** shows one visible pick per burst alongside single photos, sorted by
quality with unscored photos last. **Select all** applies to this view. Turn Best shots
off to return to the previous grouping. On phones, **Show fewer** and **Show more**
adjust how closely a selfie must match.

Things to know:

- **Nothing is deleted.** Hiding only changes what the gallery lists, and never touches your
  photo folder. A hidden photo still opens and downloads like any other shared photo.
- **A guest's own photos are never hidden.** In **Your photos** and the family views a burst may
  be stacked, but every frame is there; **Select all** and the zip include every frame.
- **Guests can show hidden shots:** when something is hidden, All photos (and a person or family
  link) has a **Show hidden** button with the number hidden. It lists them too, marked "Hidden".
- **You can show a hidden photo to everyone:** in the **Photos** tab set **Show** to **Hidden**
  and click **Show to guests** on the photo (**Hide again** undoes it). The choice follows the
  file's path, so it survives re-analysis and rescans.
- **Cleanup strictness** (Strict, Normal, Loose) sets how alike photos must be to stack and how
  much worse a shot must be to be hidden. Strict stacks and hides the least.
- The extra models are optional. With **Extra photo analysis** off, closed eyes are not
  measured, so shots are hidden for blur alone, and the best frame is picked from sharpness,
  size and pose.
- The thresholds are research defaults, not tuned on wedding photos. Check the **Hidden**
  filter before the event.
