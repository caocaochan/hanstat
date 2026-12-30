# Contributing Mascot Sprite Sheets

Want to add a new mascot to 夜读? Each mascot is a pair of pixel-art PNG sprite sheets—one for **day** and one for **night**—stored in `assets/mascot/`.

## 1. File format & size

- **Two files per mascot:** `<name>-day.png` and `<name>-night.png`
- Use 12 columns and 9 rows. A 70 × 78 frame gives an 840 × 702 sheet. A 140 × 156 frame gives a 1680 × 1404 sheet and needs a source density of 2 in `reading-core`.
- Use indexed or RGBA PNG with a transparent background and fully opaque art. Both renderers round up to a whole number of device pixels per source pixel.
- **Pixel art style:** Sprites are drawn with nearest-neighbour scaling (`2×` on standard displays), so keep pixels crisp with no anti-aliasing or blur. Adding a 1 px light outer rim around the dark outline (existing sheets use `#e6e9f5` for day and `#aab4ec` for night) keeps the character legible on both light and dark themes.

See the default chibi flutist’s [day](../../assets/mascot/flute-guqin/wuxian-chibi-day.png) and [night](../../assets/mascot/flute-guqin/wuxian-chibi-night.png) sheets for a 2× example, or [Konghou](../../assets/mascot/konghou-day.png) for 1×.

## 2. Sprite sheet layout

Each row has **12 frames** (columns `0–11`) forming one seamless sway loop (hair, robes, ribbons, etc.):

| Row | State | Details |
| --- | --- | --- |
| `0` | **Idle** | Eyes open, neutral mouth. Plays at 5 fps, then rests on frame `0`. |
| `1` | **Blink** | Same pose as Idle, eyes closed. |
| `2` | **Talk (quiet)** | Idle pose, mouth closed / slightly open. |
| `3` | **Talk (medium)** | Idle pose, mouth half open. |
| `4` | **Talk (loud)** | Idle pose, mouth wide open. |
| `5` | **Cheer (quiet)** | Goal-met celebration (e.g. arms up, happy eyes), mouth quiet. |
| `6` | **Cheer (medium)** | Celebration pose, mouth medium. |
| `7` | **Cheer (loud)** | Celebration pose, mouth wide open. |
| `8` | **Idle action** | Plays for 7 s after 2 minutes idle (e.g. playing an instrument, meditating, reading). |

**Day vs. Night:** During night hours (18:00–06:00 by default), the app switches to `<name>-night.png` and draws animated fireflies behind the mascot. Existing night sheets use cooler moonlit shading with a book and glowing firefly bag (囊萤夜读), though any night-themed variation works.

## 3. Rules enforced by tests

The measurements below are in 70 × 78 layout units. Multiply crop coordinates and dimensions by the source density and the minimum fill by its square. Keep at least one transparent source pixel around each frame.

Keep these constraints in mind so your sheets pass automated checks:

- **1 px empty border per cell:** No non-transparent pixel may touch the outermost edge of its `70 × 78` frame (`x = 0`, `x = 69`, `y = 0`, or `y = 77`). Keep all art within `x = 1..68`, `y = 1..76`.
- **Minimum fill:** Every frame (all 108 cells in both sheets) must have **more than 800 non-transparent pixels**.
- **Settings thumbnail crop:** The mascot picker crops **Row 0, Frame 0** of the day sheet to `x = 4..65`, `y = 5..75` (`62 × 71 px`), which must also contain > 800 non-transparent pixels. Center your character comfortably inside that box, with the head in the upper middle so speech bubbles line up beside it.

**Seasonal hats:** A new design also needs a line in `HEADS` (`crates/reading-core/src/seasonal/mod.rs`): the middle between the eyes (not of the hair), the bottom edge of a hat's brim and the hat's size, all in pixels of your sheet. If the head moves up in other frames than the existing sheets, add that to `head_lift` in the same file. The ignored test `hat_pictures` writes every hat for looking at.

## 4. Submitting your sprite sheets
