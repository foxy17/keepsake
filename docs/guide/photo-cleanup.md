# Photo analysis and cleanup

[All guides](../index.md) · [Guest visibility](hosting-an-event.md#choosing-what-guests-see)

## Photo analysis

Open **Photos → Analysis** on a picture to see why Keepsake chose it. A solid box marks a main subject. A dashed box marks a background face. If the picture belongs to a group of similar shots, the strongest frame is marked **Best**.

Indexing measures face sharpness, size and pose. It groups similar photos taken close together into a burst. If the camera's capture time is missing, Keepsake uses the file time and only groups very close copies.

## Extra photo analysis

1. In **App settings**, turn on **Extra photo analysis**. The first download is about 28 MB. Review the [model terms](model-licence.md) first.
2. After the switch shows **On**, open the event and choose **Indexing → Analyse photos**.
3. Open **Analysis** again to see eye, smile and quality readings. Uncertain results may say **Can't tell**.

**Zero photos analysed** can mean that indexing already filled in every available result. The button checks only photos with missing or outdated readings. It leaves the original files and existing face matches alone.

On a **gallery-only** server, run analysis on the processing computer before [exporting the library](docker-and-vps.md#index-on-your-pc-serve-from-the-vps).

## Tidying similar and bad shots

Open **Event settings → Photo analysis → Cleanup**.

| Mode | What guests see |
| --- | --- |
| Off | Each shared photo appears separately. |
| Collapse similar shots | A burst appears as one tile. Tap **+2 similar** to open the other frames. |
| Collapse and hide bad shots | Weaker shots start out hidden in All photos and personal links. Guests can reveal them with **Show hidden**. |

**Automatic cleanup is a viewing preference.** A hidden frame is still shared. To stop access, select it in **Photos** and choose **Hide**. [Compare the visibility controls](hosting-an-event.md#choosing-what-guests-see).

### Review the results

- In **Photos**, set **Show** to **In a burst** or **Hidden**. Choose **Show to guests** to restore a weak shot to the normal view. **Hide again** reverses that choice.
- **Cleanup strictness** controls how readily Keepsake groups and hides photos. **Strict** groups and hides the fewest. **Background faces** controls which faces count as main subjects.
- With the extra models off, cleanup uses blur for hiding. A burst keeps at least one visible frame. Check the results yourself, especially for group portraits.

### Guest controls

**Group similar photos** switches stacking on or off when available. The browser remembers the choice. In **Your photos** and family views, cleanup does not hide weaker matches.

**Best shots** ranks photos by quality and shows one visible pick per burst. Photos without scores appear last. **Select all** applies to that view. Turn off Best shots to return to normal grouping. **Show more** and **Show fewer** adjust the range of selfie matches instead.
