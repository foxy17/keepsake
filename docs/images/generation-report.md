# SelfieSift banner generation

Generated with the built-in image generation tool. No reference images were used.

Selected: `docs/images/selfie-sift-banner.png` (copy of candidate 02).

Winner rationale: Candidate 02 has simpler faces and a more spacious asymmetric layout, so the recurring guest and selected photographs read clearly at README size.

## Candidate 01

Path: `docs/images/candidates/candidate-01-centered.png`

Prompt:

Use case: illustration-story. Asset: README header banner for a private wedding photo finder, 1600 x 640 pixels, wide 2.5:1 composition. Create one original matte risograph editorial illustration on warm cream paper. A relaxed hand holds a charcoal smartphone near the center; its screen shows a simple 2 by 2 grid of wedding snapshots, each including the SAME guest with a distinctive dusty terracotta shirt. Around the phone, a loose horizontal scatter of cream-bordered printed wedding photographs shows small groups celebrating, with two photographs containing that guest marked by small sage checkmark stamps. Tiny stylized people only, friendly geometric silhouettes, faces made from minimal marks, no real likeness. Flowers and the wedding couple appear only inside the photographs. Strong readable silhouette and generous breathing room, all important content fits comfortably inside the wide banner. Muted warm cream, dusty terracotta, sage and charcoal only. Human-made mid-century screenprint aesthetic, bold cut-paper shapes, dry ink, subtle visible paper fibers and grain, tiny irregularities and slight print misregistration. Flat printed artwork, no realistic light or dimensional rendering. No words, letters, numbers, logos, brand names, watermarks, UI text or fake writing. No glossy 3D, neon, gradients, purple-blue palette, plastic skin, lens flare or detailed faces.

## Candidate 02 (selected)

Path: `docs/images/candidates/candidate-02-spacious.png`

Prompt:

Use case: illustration-story. Asset: wide README banner, 1600 x 640 pixels or exact 2.5:1 aspect ratio. An original spare mid-century editorial screenprint about finding yourself in a wedding album. Warm off-white uncoated paper background, quiet and spacious. A charcoal phone held in a simple flat terracotta hand occupies the right-center. On its screen: exactly four small image tiles in a 2 by 2 grid, each showing the same anonymous guest in a dusty terracotta shirt at a wedding with different companions; no UI text. Across the left half, three slightly overlapping cream-bordered printed photographs fan out: one wedding couple, one group of guests, one with the terracotta-shirt guest and a sage circle containing a white checkmark. Make the recurring guest visually recognizable through clothing and hairstyle, not detailed facial features. Give the phone and prints ample empty cream margins above and at the sides. Use confident asymmetric placement, large simple geometric silhouettes, tiny minimal faces, paper cutout-like contours and restrained handprinted imperfections. Limited muted warm cream, earthy dusty terracotta, grey sage and ink charcoal palette. Fine subtle paper grain, dry screenprint ink, slightly misregistered colored layers; matte and flat. No extra decoration outside the photographs, no arrows or connecting lines, no words or letters anywhere, no numbers, logos or watermark. No realism, glossy 3D, plastic skin, neon, gradients, lens flare or elaborate faces. One clean illustration, not a contact sheet of design alternatives.



## Professional colour refresh — 2026-12-06

Generated two logo candidates and two banner candidates using the built-in image generation tool. Both banners use logo candidate 02 as their visual reference. Resizing used Pillow Lanczos; no artwork was drawn or retouched in code.

### Selected deliverables

- `docs/images/logo.png`: 1024 x 1024 RGBA PNG, transparent background.
- `docs/images/logo-512.png`: 512 x 512 RGBA PNG, transparent resized copy.
- `docs/images/selfie-sift-banner.png`: 1600 x 640 PNG, white background.

Logo winner: candidate 02, because the photo-stack silhouette, person and green check clearly convey finding a person's photos and remain recognizable at 32 pixels.

Banner winner: candidate 02, because its horizontal icon/title arrangement, generous white space and highlighted phone tiles give a clearer, calmer product-page hierarchy. Both exact strings were visually verified: "SelfieSift" and "Take a selfie. Find your photos."

The icon uses the requested four-colour direction without a pinwheel/petal arrangement. Generated colours have slight tonal variation rather than exact flat hex fills. The optional SVG was skipped because a manual trace would only approximate the generated contours and shading. No app code, README text, tests or commits were changed by this task.

### Preserved files

- `docs/images/candidates/logo-01-viewfinder.png`: 1254 x 1254, non-winning original.
- `docs/images/candidates/logo-02-photo-stack.png`: 1254 x 1254, winning original before resizing.
- `docs/images/candidates/banner-01-stacked-title.png`: 1983 x 793, non-winning original.
- `docs/images/candidates/banner-02-horizontal-title.png`: 1983 x 793, winning original before resizing.
- `docs/images/candidates/logo-32px-preview.png`: 256 x 256 nearest-neighbour enlargement of a 32 x 32 icon, used for visual inspection.

The previous risograph assets were moved intact to:

- `docs/images/candidates/old-riso/selfie-sift-banner.png`
- `docs/images/candidates/old-riso/candidate-01-centered.png`
- `docs/images/candidates/old-riso/candidate-02-spacious.png`

The earlier paths recorded above describe the original generation; the archive paths here are their current locations.

### Logo candidate 01 prompt

Use case: logo-brand. Create one original app icon for a selfie-based private photo finder. Square 1024x1024 with a genuinely transparent background. Crisp professional flat vector-style design, visually legible at 32 pixels. A simple bold blue #4285F4 rounded-square camera viewfinder frame with a small gap in its bottom-right corner. Inside it, one very simple blue person symbol formed by a circular head and broad rounded shoulder arc. A green #34A853 circular badge with a chunky white checkmark overlaps the frame at the bottom right. Two small but substantial accent segments on the top edge of the frame, red #EA4335 at upper left and yellow #FBBC05 at upper right; the overall frame remains predominantly blue. Balanced geometric construction, consistent heavy stroke weights and generous interior negative space, centered with 12 percent safe padding. Show only the mark, no enclosing white app tile. No text or letters. No gradients, shadows, shine, texture or 3D. Must be an original mark: absolutely no pinwheel, no flower or petals, no four overlapping shapes around a center, no resemblance to any Google logo. The four requested colors are just the palette. No watermark.

### Logo candidate 02 prompt (selected)

Use case: logo-brand. Create a single original icon for a selfie photo-finder app, square 1024x1024, isolated on genuinely transparent background. Design: two clean slightly offset rounded rectangular photo cards, a yellow #FBBC05 rear card peeking out at the upper left and a white front card with a bold blue #4285F4 outline. The front card contains one extremely simple blue person symbol, a circular head above a rounded shoulder shape. A small red #EA4335 circular camera dot sits at its upper right. At the bottom-right corner place a green #34A853 round badge with a thick white check, clearly separate from the face. Professional, crisp, precisely flat vector-style shapes with solid uniform colors, no gradients at all, no texture, no outlines except the blue front-card border. Strong large shapes, generous negative space, simple enough at 32 pixels, centered with 12 percent safe padding. No text, letters, numbers or watermark. Entire artwork is a single unified icon, not a presentation sheet. No pinwheel, no petals, no flower, no four overlapping shapes around a center, no Google logo or other existing brand mark. No 3D, gloss, lighting, cast shadow or glow. Borrow only the requested four colors.

### Banner candidate 01 prompt

Reference: `docs/images/candidates/logo-02-photo-stack.png`.

Use case: ads-marketing. Create a professional README hero banner, 1600x640, wide exact 2.5:1 landscape composition, clean white background. Input image is the chosen original app icon: use it as the identity reference, reproduce its stacked yellow photo card, blue outlined white front card with simple blue person, red camera dot and green check badge closely, as a small clean flat icon on the left. Composition: generous 7 percent margins. Left 55 percent: place the reference icon at a tasteful modest size above a large dark charcoal geometric sans-serif wordmark spelled exactly 'SelfieSift'. Under it, one smaller grey sans-serif line spelled exactly 'Take a selfie. Find your photos.' These are the ONLY words in the whole image, with exact capitalization and punctuation. Right 40 percent: an upright flat charcoal-outlined smartphone with white screen displaying six neat photo tiles in a 2-column by 3-row grid, containing minimal anonymous geometric person silhouettes and small group scenes; two tiles have blue outlines and little green check badges. A few simple offset photo cards peek from behind the phone. Accents only blue #4285F4, red #EA4335, yellow #FBBC05, green #34A853, plus pale neutral greys. White space dominates. Refined modern software landing-page illustration with crisp vector-like geometry and entirely flat solid colors, not a handprint style. The phone is a simple illustration, not a photoreal device, and all people are icons with no detailed faces or real likeness. Keep all artwork inside canvas. No other text, no fake interface writing, no numbers, no Google logo, no flower or pinwheel, no other brand logos, no watermark. No glossy 3D, gradients, glow, heavy shadows, neon, grain or texture.

### Banner candidate 02 prompt (selected)

Reference: `docs/images/candidates/logo-02-photo-stack.png`.

Use case: ads-marketing. Make one polished clean software README header, wide 1600x640, 2.5:1 aspect ratio. Background pure white, abundant breathing room. Use the attached original stacked-photo app icon as an identity reference: yellow rear photo card, blue-outlined white front card with a blue person, red small camera dot and green check badge. Preserve that recognizable design, no pinwheel or petals. Composition is calm, left aligned and professional: at x roughly 9 percent of the banner, y 28 percent place a small icon about 13 percent of banner height immediately to the left of the bold charcoal sans-serif title 'SelfieSift'. Beneath that lockup on the left, the exactly spelled grey line 'Take a selfie. Find your photos.' at a smaller size. Text is exactly those two strings and nothing else. Leave large white space around and below the left lockup. Right side: one flat illustrated smartphone, occupying roughly 33 percent of canvas width and 80 percent of canvas height, modest charcoal rounded outline and white screen. Six illustrated photo tiles in a two-column three-row grid fill the phone, tiny faceless geometric people shown in individual and group snapshots. Three selected tiles feature clear thin blue borders and small green checkmarks. Behind the phone only two very light grey offset photo cards, with restrained yellow and red edge accents. Accent palette blue #4285F4, red #EA4335, yellow #FBBC05, green #34A853 plus neutral greys. Entire design is crisp flat solid shapes, straight-on and planar, no shading, no shadows or gradients, no 3D, no glossy hardware, no texture or grain. People must be generic abstract icons without any real likeness. No fake UI text, no numbers, no logos besides the supplied original mark, no Google or other existing brand logos, no watermark. Strong but restrained visual hierarchy, clean landing-page designer aesthetic.


## Keepsake rename and wedding-sharing repositioning — 2026-12-06

Created two original logo candidates and two banner candidates with the built-in image generation tool. Selfie search is no longer the visual headline: the identity uses a heart in a photo stack, and the banner presents a shared wedding album. Both banners used logo candidate 01 as the visual identity reference. Pillow Lanczos was used only for requested export resizing.

### Final deliverables and selection

- `docs/images/logo.png`: 1024 x 1024 RGBA PNG, transparent background.
- `docs/images/logo-512.png`: 512 x 512 RGBA PNG, transparent resized copy.
- `docs/images/keepsake-banner.png`: 1600 x 640 RGB PNG, white background.

Logo winner: candidate 01, because the large heart and bold photo-stack silhouette communicate treasured wedding photos and remain recognizable at 32 pixels.

Banner winner: candidate 01, because the clear wedding album scenes, heart markers and uncluttered layout best retain the requested flat product-page style; candidate 02 communicates distribution more explicitly but is busier and adds shadows around its photo cards.

Visually verified the final banner text exactly: "Keepsake" and "Wedding photos, shared with every guest." The tagline wraps after "shared". Verified final dimensions, transparent logo alpha, and readability of the icon at 32 pixels. Generated colours retain slight tonal variation rather than exact solid hex fills.

### Candidate files

- `docs/images/candidates/keepsake-logo-01-heart-stack.png`: 1254 x 1254, winning generated original.
- `docs/images/candidates/keepsake-logo-02-envelope.png`: 1254 x 1254, alternative.
- `docs/images/candidates/keepsake-banner-01-album.png`: 1983 x 793, winning generated original.
- `docs/images/candidates/keepsake-banner-02-sharing.png`: 1983 x 793, alternative.
- `docs/images/candidates/keepsake-logo-32px-preview.png`: 256 x 256 nearest-neighbour enlargement of the icon at 32 x 32 for visual QA.

### Archived SelfieSift assets

Moved the previous files intact, with before/after SHA-256 hashes checked, to:

- `docs/images/candidates/selfie-sift/logo.png`
- `docs/images/candidates/selfie-sift/logo-512.png`
- `docs/images/candidates/selfie-sift/selfie-sift-banner.png`

Earlier report entries preserve historical paths. This task only edits `docs/images/`; it does not update README references or app branding and makes no commit.

### Keepsake logo candidate 01 prompt (selected)

Use case: logo-brand. Create a single original app icon for Keepsake, a wedding and engagement photo-sharing app. Square 1024x1024, genuinely transparent background. A clean bold keepsake photo stack: two offset rear photo cards, one solid yellow #FBBC05 peeking out above and to the left and one solid green #34A853 peeking out slightly to the right. The front photo card is upright, white-filled, with a strong blue #4285F4 rounded rectangular border and a slightly wider white bottom margin like a printed instant photograph. Center one large simple red #EA4335 heart inside the blue-bordered photo card. The heart is the only content inside the photo; no face, person, checkmark or camera dot. Make the stack a unified compact silhouette, heart and border very legible at 32 pixels, centered with 12 percent transparent padding. Professional welcoming flat geometric vector-style design, perfectly uniform solid colour fills and crisp edges, balanced proportions, minimal details. No text, letters or watermark. No pinwheel, petals, flower or Google or other brand mark. No gradients, shading, glow, texture, gloss, 3D or shadows. The four requested colours are only a palette, not a reference to any existing logo.

### Keepsake logo candidate 02 prompt

Use case: logo-brand. One original app icon for Keepsake, wedding photos shared with guests. Square 1024x1024, transparent background. A very simple open blue #4285F4 envelope containing two small white photo cards that project above its opening: rear card with a yellow #FBBC05 thick top edge, front card with a green #34A853 thick top edge. A single large red #EA4335 heart is centered on the WHITE front face of the envelope. The envelope has a bold blue outline and bold blue diagonal flap-fold lines which stop before the heart, keeping the heart distinct. Friendly geometric shapes with rounded corners, compact cohesive silhouette, thick strokes and large heart for recognition at 32 pixels. White fills are opaque; everything outside the mark is genuinely transparent. Center with 12 percent safe padding. Clean professional flat vector-style artwork, solid uniform colours only, no shading, gradient, texture, shadow, gloss or 3D. No people, faces, camera, selfie symbol, checkmark, text, letters, numbers or watermark. No pinwheel or overlapping petals, no Google or any other existing brand logo. Use blue, red, yellow and green purely as a colour palette. Single icon only.

### Keepsake banner candidate 01 prompt (selected)

Reference: `docs/images/candidates/keepsake-logo-01-heart-stack.png`.

Use case: ads-marketing. Create one professional flat README hero banner for Keepsake, a wedding and engagement photo-sharing app for couples and their guests. Wide 1600x640, exact 2.5:1 composition, white background and generous margins. Use the attached original logo as the visual identity reference, closely preserving its blue-bordered white instant-photo card containing a red heart, with yellow and green photo cards behind. On the left half: the small logo immediately left of the large bold charcoal sans-serif title spelled exactly 'Keepsake'. Under this lockup in smaller grey sans-serif, tagline spelled exactly 'Wedding photos, shared with every guest.' It may wrap naturally into two lines. These are the ONLY words anywhere in the image. On the right: one flat upright charcoal-outline phone with white screen, showing a neat two-column three-row grid of six wedding photographs illustrated as simple geometric scenes: wedding couple with bouquet, friends celebrating, tiered wedding cake, dancing guests, a couple under a floral arch, and a family group. Use minimal faceless people with no real likenesses. Two of the photo tiles have small red heart badges to indicate personal keepsakes. Behind the phone, two slightly fanned photo cards with blue and yellow edges. Maintain strong white space and an uncluttered professional software product-page look. Palette is blue #4285F4, red #EA4335, yellow #FBBC05, green #34A853 plus greys and tiny neutral skin-tone shapes in the illustrations. Solid flat fills and clean geometry. No selfie-taking pose, face scan frame, camera recognition symbol or search icon. No fake interface text, no extra lettering, no watermark, no Google or other brand marks or pinwheel. No 3D, gloss, shadow, gradients, neon, grain or texture. Keep all elements inside safe margins.

### Keepsake banner candidate 02 prompt

Reference: `docs/images/candidates/keepsake-logo-01-heart-stack.png`.

Use case: ads-marketing. Create a refined flat white software landing-page README banner for Keepsake, a wedding and engagement photo-sharing service where the couple shares an album and every guest receives their own memories. Wide 1600x640, 2.5:1 aspect ratio. Use attached image as the chosen original logo reference: blue-bordered white photo card with red heart, yellow and green photo cards behind. Reproduce it cleanly at small size beside the title. Left 52 percent is a spacious brand block: icon then large bold charcoal sans-serif 'Keepsake', with a grey tagline below spelled exactly 'Wedding photos, shared with every guest.' in two balanced lines if needed. Only these two text strings; no other writing. Right side has an upright simple flat white phone with charcoal outline showing six wedding photo tiles in a two-column three-row grid: couple with bouquet, celebrating guests, wedding cake, dancing couple, family group, friends at reception. People are anonymous simple faceless geometric illustrations. Two tiles have tiny heart badges. To the outer right of the phone, two small printed photo cards fan toward two small circular guest avatars, suggesting wedding memories being shared; keep these secondary and well separated, with only short fine grey connection lines if useful. Clear white margins, no crowding. Palette: blue #4285F4, red #EA4335, yellow #FBBC05, green #34A853 and greys, minimal neutral skin tones. Large simple shapes and crisp edges, planar flat fill illustration, no light effects. No selfie-taking, biometric recognition or search symbols. No gradients, shadows, 3D, glossy shine, grain, texture, fake UI text, gibberish, real likenesses, Google pinwheel, petals or existing brand marks, no watermark. Wedding album sharing is the story.
