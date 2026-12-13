# People and families

← Back to [Keepsake](../../README.md)

Contents:

- [People](#people)
- [Sharing a person or a family](#sharing-a-person-or-a-family)
- [Family views and Not me for guests](#family-views-and-not-me-for-guests)

## People

After indexing, Keepsake groups the faces it found into people. Open the event's **People** tab
to see them: one card per person, with a face and the number of photos. The tab is for you
alone. Guests never get a list of people or faces, and the face pictures are served only on the
dashboard.

Grouping is a best guess, made from the face models alone. Expect some mistakes: one person
split over two or three cards, or two look-alikes on one card. Children, whose faces change
quickly, and people in heavy make-up often end up split into several people. You correct it
like this:

- **Merge:** click **Merge people**, pick the cards that are one person (the first one you pick
  is kept) and click **Merge**. Under **Maybe the same person** Keepsake suggests pairs it is
  unsure about: click **Same person** or **Different people**.
- **Move wrong faces out:** open a person, tick the faces that are someone else under **Faces**,
  click **Not this person** and choose **Someone new**, **Nobody** or **Someone else**.
- **Name, hide and mark the couple:** on a person's page, type a name, click **Hide this
  person** for anyone you don't want in the list (they move to **Hidden people**), and tick
  **One of the couple** on the two of you.
- A person's page lists their photos, with filters for **Alone**, **With others**,
  **Group (5+)**, **Together with…** someone else, and **Main subject only**.

Your corrections are kept. Keepsake regroups by itself after indexing and when you change a
grouping setting, and **Regroup** starts one by hand. Merges, moved faces, names, hidden people
and the couple stay as you set them, also after a rescan, and also when a photo was edited and
indexed again. Renaming or moving photos in the photo folder keeps them too: a correction whose
file has a new name finds its face again by how it looks.

If the tab says "Run Analyse photos on the Indexing tab to group people.", the photos were
indexed by an earlier version of Keepsake. Run **Analyse photos** on the **Indexing** tab once
and the people appear.

The **People** card in the event's **Event settings** tab holds the settings:

- **People grouping** turns grouping and the People tab on or off for the event.
- **Grouping strictness:** **Strict** joins two faces only when they look very much alike, so
  people are split more often. **Loose** joins faces more readily, so different people are
  merged more often. **Normal** is in between. If you see many split or merged people, try the
  other settings; the people are regrouped as soon as you change it, and your corrections stay.
- **Background faces** (in the **Photo analysis** card) also decides who a photo is "of": a face
  smaller than that share of the largest face in the photo is in the background, and does not
  count for families, links or the **Main subject only** filter. Faces that only become main
  subjects after you lower it have no eye, quality or smile readings.

Like the analysis ones, the grouping thresholds are research defaults. They were not tuned on
wedding photos.

## Sharing a person or a family

A person's page can make a link to that person's photos. Click **Create link** under **Share
link**. The link is the event's address with a code at the end (`/e/<event>/?k=…`). With the
public link running, **Copy** puts the full address on the clipboard; without it the page shows
only the part after the address. Whoever opens the link types their name and, if set, the event password,
and then sees that person's photos straight away, with no selfie. They can still take a selfie
for their own photos, and browse All photos if you allow it. Someone who already joined the
album in the same browser gets the link's photos as soon as they open it, without typing the
password again; a link opened later replaces an earlier one in that browser.

Guests who open the link see the name you gave the person (or the family) as the title of their
photos. Choose a name you are happy for them to read.

Keepsake also suggests **Families**: people who are often in photos together, leaving out the
couple. Until you tick **One of the couple** on two people, Keepsake takes the two people in the
most photos to be the couple. **Accept** a suggestion to give the family a name and a link of its
own, which shows the photos of every member. **Dismiss** the ones that are wrong.

- A link shows the shared photos in which the person, or a member of the family, is a main
  subject. Photos you mark "Not shared" stay out.
- The number of visits shows next to each link.
- **Revoke** stops a link at once. A guest who still has the page open is told "This link is no
  longer active." within about 15 seconds, and carries on as an ordinary guest. Anyone who opens the link later sees the same sentence and can go on to the album with
  the password.
- Turning off **Person links allowed** or **People grouping** (in the **People** card) stops
  every person and family link of the event until you turn it on again. A page that is open
  notices within about 15 seconds. A link also stops when the event's link closes
  or the event is closed.
- A link follows your corrections. A person merged into another keeps working as the merged
  person.

## Family views and Not me for guests

With **Guests can add a family member** on (the default), a guest who has taken a selfie can
choose **Add a family member** and take a photo of a partner, a child or a parent, up to six
people. Their **Your photos** tab then has three views: **Me**, **My family** (photos of the
guest or any of them) and **All of us together** (photos of all of them at once). **Remove
family members** forgets them. Like the selfie, these photos are only used for the search and
never saved to disk.

In the guest's own photos, the full-screen view has a **Not me** button. It takes the photo out
of their photos (and family views), with **Undo** for a few seconds. The choice is kept for that
guest, also after a new selfie or a restart. It changes nothing for anyone else, and the photo
stays in All photos.
