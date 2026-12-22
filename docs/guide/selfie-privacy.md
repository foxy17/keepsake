# How selfie matching works, and where face data goes

[All guides](../index.md) · [Adjust matching](tuning-matching.md) · [Model terms](model-licence.md)

When a guest takes a selfie, it goes to the computer running Keepsake. The software turns the face into a list of 512 numbers and compares it with the faces found in the event photos. Keepsake does not save the selfie to disk. It holds the numbers in memory and forgets them after about an hour of inactivity.

## What is stored, and where

| Data | Where it is kept | For how long |
| --- | --- | --- |
| Original photos | The folder you chose | Until you delete them |
| Numbers describing each face in the event photos | The database in Keepsake's data folder | Until the photo or event is removed from Keepsake |
| A guest's selfie image | Memory, while it is matched | Not saved to disk |
| Numbers from a guest's selfie | Memory | About an hour after the guest stops using the gallery, or until a restart |
| Names, contact details and visits | The database in Keepsake's data folder | No automatic cutoff |

Indexing finds every face in the album, including people who never open the gallery. Tell guests that you use face search. Laws on face data differ between countries, so check the rules that apply to you.

Protect the data folder and its backups. They hold face data and guest details.

## When data leaves your machine

There is no Keepsake cloud, and the app has no analytics. Traffic between guests and your gallery still uses the internet. If you start a temporary public link, it passes through [Cloudflare](sharing-links.md#sharing-with-the-public-link). With your own domain and server, you choose the route.

The face models are downloaded once, about 280 MB, the first time you use them. Matching then runs on your machine.

## How accurate is it?

On 6,000 pairs from the public LFW face set, the models gave the right answer for 99.55% of pairs at Keepsake's default setting. A selfie search on the 293-photo sample event took about 0.17 seconds. These were small tests on one PC, on 6 December 2026. [See the full results and limits](../eval-baseline.md).

Expect some mistakes at a real wedding. Relatives look alike, and faces in the background are small and blurred. A guest can choose **Not me** on a wrong match, and you can [change the matching strictness](tuning-matching.md).

## Share photos without a selfie

- Send [a personal or family link](people-and-families.md#sharing-a-person-or-a-family).
- Let guests browse **All photos** or **Highlights**.
- Share [a folder you picked by hand](sharing-links.md#share-a-folder).

If a photo should not be seen by anyone, use **Hide**. Selfie matching is a way to find photos. It is not a lock, so never rely on it to keep a photo private. [Compare the visibility settings](hosting-an-event.md#choosing-what-guests-see).
