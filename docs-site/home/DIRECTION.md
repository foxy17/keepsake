# Keepsake landing page: direction

The home page. MkDocs adds the built page, the guides, and the Features and Open source pages (`docs-site/pages`) into one site.

- **Skills**: build-awwwards-quality-sites (acceptance bar), frontend-design (web-design skill).
- **Audience**: developers and self-hosters. They install it, and guests only ever see the gallery. The subject is sharing photos from any event; a wedding is one example among several. Lead with the command, the source and measured numbers.
- **Visual thesis**: an event makes a flood of photos. One long ribbon of prints dances across the page, and each guest walks off with their own.
- **Hero focal asset**: the ribbon of printed photos. Pick a guest and their prints leave the ribbon.
- **Type**: Rozha One for headings, a fat Indian display face with wedding-card manners. Anek Latin (Ek Type) for everything else, using its width axis. Spline Sans Mono for code only.
- **Colour**: kumkum red `#a3222e`, butter `#ffdf8d`, pink `#f7abb0`, plum `#39252e`, paper `#fff6e6`. Each beat owns one full field of colour.
- **Sequence**: hero with the install line, one folder, a selfie, their photos, the kinds of share link, benchmarks, where data lives, the dashboard, questions, install, walk home, footer.
- **Honesty**: numbers come from `docs/eval-baseline.md`. Face boxes come from a real Keepsake 0.4.8 run on these photos. Guests are assigned by hand, because at the default threshold the matcher confuses these generated faces.
- **Motion**: scroll moves the same prints from ribbon to album wall to one guest's handful. Headings arrive word by word. Between two scenes of the story, the page finishes the move once a visitor is 12% of the way and lets go (`src/story/autoscroll.js`). Nothing else moves unasked.
- **Smooth scroll**: Lenis. Locomotive Scroll 5 wraps Lenis and adds its own in-view layer, which would duplicate ScrollTrigger.
- **WebGL**: yes, through a small renderer of our own (`src/story/renderer.js`), because Three.js was most of the page's script. 120 prints change formation in depth, which DOM elements cannot do smoothly. The canvas draws the prints and nothing else.
- **Fallback**: without JavaScript, WebGL or motion, still renders of the same formations take the canvas's place.

## Assets

| Files | Source |
| --- | --- |
| `kabir-*`, `meera-*`, `riya-*`, `trio`, `home`, `walk`, crowd cells in `atlas-*` | Generated for this page on 2026-12-24 with Gemini image generation (Antigravity CLI). Fictional people. |
| `dance`, `hug`, `toast`, `waltz`, `sparkler`, `couple`, the three portraits | Keepsake's own earlier generated photos. Fictional people. |
| `shot-*` | Real Keepsake screenshots with the fictional event. |
| `mark.svg` | Keepsake's logo. |
| `still-*` | Rendered from this page's own scene by `scripts/stills.mjs`. |
| Interface icons | Solar by 480 Design, CC BY 4.0, through Iconify. |
| Fonts | Rozha One, Anek Latin and Spline Sans Mono, SIL Open Font License. |

## Build

`npm ci`, then `npm run build`. `npm run site` also builds the guides, if `mkdocs==1.6.1` is installed for the `python` on your path. Preview everything with `npx vite preview --outDir ../../dist/site --port 4173` and open `/keepsake/`. `node scripts/check.mjs` tests that preview when `URL` is set to it.
