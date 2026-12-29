# Reed

Each SVG is the source for one interface icon on desktop and Android. Choose by action. For example, `progress` opens Progress, `calendar` selects a date and `book-analysis` opens one book’s report.

## Adding an icon

1. Add a lowercase, hyphenated SVG here. Use letters and hyphens only. For example, `save-passage.svg` generates `Icon::SavePassage` on desktop and `Glyph.SavePassage` on Android. Both builds discover files automatically.
2. Draw on a 24 × 24 viewBox. Keep the outline roughly within 2–22. Use plain path elements with explicit `fill="none"`, `stroke="currentColor"`, `stroke-width="1.95"`, and round caps and joins. Use separate `fill="currentColor"` paths for solid details. Use even-odd fill, bake transforms into the path and avoid groups, CSS and external references. See [Replay](replay.svg).
3. Use the same name for the same action in both apps. Keep tint, accessible labels, button size and click handling on the control. Check the icon at 16 and 22 pixels in both themes and in monochrome.

Rust embeds the SVGs via `build.rs`. GPUI caches a tintable mask for each path and size. Gradle’s `generateReedIcons` task extracts the same paths into Kotlin and Compose parses each path on first use. Active controls use a 2.55 stroke. Bookmarks, saved-word icons (with even-odd cutouts for the two word bars) and rating stars fill in. Both renderers preserve small solid details.

Progress can send the filename stem directly as its icon key. [aliases.txt](aliases.txt) maps older keys to stems, one pair per line. The empty key denotes an incomplete item. New icons need no entry there.

The desktop tests in `src/desktop/icons.rs` check both states and the Progress directory. Android’s `ReedTest.renderEveryIcon` draws all icons in both states on a 16-pixel canvas.
