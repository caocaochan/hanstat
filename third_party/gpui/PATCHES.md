# gpui, vendored

- Source: crates.io `gpui` 0.2.2 (the version `Cargo.lock` pins). Licence:
  Apache-2.0 (`LICENSE-APACHE`).
- Copied: `src`, `resources`, `build.rs`, `Cargo.toml` (the published,
  normalised one, with its `[[example]]` sections removed: the examples are
  not copied), `README.md`.
- Wired in with `[patch.crates-io]` in the root `Cargo.toml`, so `gpui-component`
  and the app build against this copy; `third_party` is excluded from the
  workspace, so its tests and lints do not run with ours.
- Why vendored: vertical text sets Latin words sideways (turned a quarter
  clockwise, JLREQ 3.2.3 / CLREQ). Every renderer (DirectX, Metal, Blade) already
  applies a per-sprite transform to glyphs, but `Window::paint_glyph` always
  passes the identity and the sprite type is crate-private. Glyph bounds are
  public only by character, not for a glyph that shaping substituted.

## Changes from upstream

1. `src/window.rs`: new `Window::paint_glyph_quarter_turn`, a copy of
   `paint_glyph` that rotates the glyph sprite a quarter turn clockwise about
   a pivot (the same matrix as `TransformationMatrix::unit().translate(pivot)
   .rotate(π/2).translate(-pivot)`, which `svg.rs` uses).
2. `src/text_system.rs`: new `TextSystem::glyph_typographic_bounds`, the
   body of `typographic_bounds` taking a glyph id instead of a character. The
   vertical reader measures where a mark's `vert` alternate puts its ink, to
   know how much of its cell may be squeezed.
3. `src/taffy.rs:312`: `0.0_f32` and `1.0_f32` literals. A path dependency's
   warnings are not capped like a registry crate's, and current rustc warns
   that this f32 fallback (rust-lang/rust#154024) will become an error.
4. `src/platform/windows/clipboard.rs`: a copied image is also offered as
   `CF_DIB`. Upstream offers only the registered `PNG` format, and Windows
   makes no bitmap from that, so programs that ask for one had nothing to
   paste.
5. `src/platform/{windows/shaders.hlsl,blade/shaders.wgsl,mac/shaders.metal}`:
   the image sprite's fragment shader keeps its texture position half a texel
   inside the tile. Upstream lets a stretched image mix in the atlas around
   it, which drew a faint line where two tiles of a comic page meet.
6. `src/window.rs`: `DispatchEventResult` is public. `Window::dispatch_event`
   is, but no other crate can call it while its result is private. The website
   view hands mouse moves over the page to the window with it.
7. `src/elements/text.rs`: text that has to end in "…" is laid out again when
   its width changes, also back to no limit. Upstream kept the first layout,
   made without a limit, so the text was cut off without the "…". Each layout
   starts from the runs of the whole text: `truncate_line` shortens the runs it
   is given, and shortened runs on the whole text can end inside a character,
   which panics in `layout_line` (the crash of 2026.12.24.00).
8. `src/window.rs`: `Window::keep_cursor`. On macOS a website lies under the
   window and chooses the cursor itself; upstream would set its own again with
   every move of the mouse.
9. `src/platform.rs`: `CLIPBOARD_FILES` and `ClipboardItem::files`. Copied
   files are told from text by their metadata, a path on each line. Upstream
   joins the names on Windows without anything between them
   (`src/platform/windows/clipboard.rs`) and doesn't read them on macOS
   (`src/platform/mac/platform.rs`).
10. `src/platform/windows/clipboard.rs`: a picture that is there as `CF_DIB`
   only (Paint, older screenshot tools) is read as a BMP file.
11. `src/path_builder.rs`: re-exports `LineCap` and `LineJoin` alongside
   `StrokeOptions` so the Review writing pad can draw smooth rounded stroke
   caps and joins through Lyon's tessellator.
12. `src/scene.rs` (`path_copy_bounds`) and the three renderers: paths that share
   a layer and overlap are copied from the path texture once, together.
   Upstream takes paths of one draw order for disjoint and copies each area by
   itself, so translucent parts and smooth edges were blended twice.
13. `src/window.rs` (`Window::paint_cropped_image`) and `src/elements/img.rs`: a
   picture with `ObjectFit::Cover` is cut to its place before its corners are
   rounded. Upstream rounds the corners of the whole picture, which lie outside
   the place, so the visible corners stayed square.
14. `src/text_system.rs` (`TextSystem::add_fonts`): forgets which fonts were not
   found. Upstream keeps a miss for good, so a font that was drawn once before
   it was added stayed the fallback font until a restart.
   `src/platform/linux/text_system.rs` keeps a list of its own, which
   `add_fonts` clears in the same way.
15. `src/elements/div.rs` (`Div::prepaint`): writes `bounds` into the tracked
   `ScrollHandle` before calling `scroll_to_active_item`. Upstream only updates
   `bounds` afterwards in `compute_scroll_offset`, so `scroll_to_top_of_item`
   on a fresh `ScrollHandle` computed `0 - bounds.top()` and overshot by the
   container's top offset.

## Updating

To move to a newer gpui, copy the same files from its crates.io package,
remove the `[[example]]` sections, re-apply the changes above and update the
version here. If upstream gains a public transformed-glyph API, use it and
delete this folder.
