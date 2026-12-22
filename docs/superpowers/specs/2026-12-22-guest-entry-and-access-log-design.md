# Guest entry fields and a grouped access log

Approved in conversation on 2026-12-22.

## Intent

The host wants to know who is behind every visit, whichever link was used, and to read the log by
person instead of by click.

## Decisions

- One entry form and one server-side check serve album, person, family and folder links. Folder
  links need no password.
- Name is always required. Each event sets phone and email to `hidden`, `optional` or `required`.
  New events hide both. Existing events keep both optional; where contact was required, phone
  becomes required and email stays optional.
- A hidden field is neither shown nor stored.
- Existing anonymous "Folder: …" sessions end with the upgrade, so those visitors are asked once.
  Their old log rows stay. A guest already in through the same link is not asked again.
- The log opens as a list of people: name, contact details, event, last seen. Expanding one loads
  that person's entries. A timeline view keeps the flat table.
- People are grouped on the server, by event, name, phone and email (ignoring case, spacing and
  phone punctuation). The browser only has loaded pages, so it could not group correctly.
- Filters: text (name, phone, email, typed name of a failed attempt), event, action, and "Hide
  failed passwords". The CSV export follows them.
- Failed passwords form one group per event.

## Approaches considered

- **Group in the browser:** no new route, but wrong beyond the first page.
- **Store a person row per guest:** a real identity, but names are unverified and merging would
  need its own screens.
- **Group in SQL when read (chosen):** correct over the whole log, no extra state to maintain.

## Non-goals

Verifying a phone or email, custom fields, merging people by hand.

## Known limits

Two guests who give the same name and no contact details share a group; the Device column tells
their entries apart. An album guest who opens a folder link for the first time is asked again,
because the two links have separate sessions.
