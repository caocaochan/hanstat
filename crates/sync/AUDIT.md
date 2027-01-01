# LAN and Dropbox sync audit

The [choice list](src/sync_choices.rs) defines 22 groups. The [shared settings](src/lan/settings.rs)
and [Android protocol](../../android/app/src/main/java/io/github/caocaochan/hanstat/LanProtocol.kt)
carry 46 preference fields and select 33 portable settings. Some fields control
file transfers or the scope of a setting. Progress contains four independent bits.

The table records the source review of both transports. A row is not a claim
that every combination of app versions, device types and flags ran on hardware.

| Group | Behaviour to check on import and subsequent export |
|---|---|
| Books | Match content IDs, follow replacements, respect local and shared deletions and allow a deliberate reimport. |
| Positions | Compare source positions, preserve the end of a book, flag conflicts and retain dated hide and unhide marks. |
| Notes | Deduplicate bookmarks and highlights. Resolve concurrent note edits consistently, including clears. |
| Comics | Preserve pages, covers and bookmarks. Keep local availability separate from a peer's available files. |
| Reading time | Deduplicate sessions, retain resets and dated start, finish and goal edits. Send an explicit return to automatic speed. |
| Progress | Independently select goals, reading history, word history and Anki history. Resume incremental transfers and deduplicate events. |
| Words | Preserve per-language levels, lists, manual changes, read rules, words learned across books, paths, analysis, overrides and word corrections. Preserve deletions through restart. |
| Saved words | Merge by identity and edit time. Retain removals across stale replay. |
| Anki | Gate settings and known-word snapshots separately. Resolve equal-time snapshots consistently and retain explicit clears. |
| Review cards | Merge card, note, deck and review records through the review store. Preserve offline changes and undo. |
| Audio | Match packs and voices by identity, check sizes and respect deletion marks. |
| Review media | Transfer attachments only when selected. Keep card data sync independent of media downloads. |
| Dictionaries | Match bundle identity and version. Respect local removals, shared deletions and installation consent. |
| Fonts | Respect file selection, deletion marks and deliberate local reinstalls. |
| Backgrounds | Match offered assets by kind and name. Do not fetch a deleted background again. |
| Goal sound | Apply the selected mascot preferences and transfer the custom sound through the asset path. |
| Reader appearance | Apply direction, typography, themes, presets, learning and read-aloud preferences. Keep screen-specific layout local unless shared. |
| Popup | Gate order, enabled dictionaries and popup preferences individually. Preserve independent pitch line and colour settings. |
| Library | Merge shelf metadata, read flags, custom fields and cells, ratings, catalogue editions and LastingTales links. A read flag alone cannot replace learned words. |
| App theme | Respect the e-reader exclusion and retain platform-specific preferences. |
| Column layout | Match custom fields by stable ID across renames and differing local IDs. Keep columns omitted by the peer in their own slots. |
| Shortcuts | Keep separate desktop and Android bindings. Accept resets for the applicable platform. |

## Convergence checks

- [Shared tests](src/lan/tests.rs) exercise reverse merge order, stale replay,
  forwarding to a third device, selected settings, equal clocks, removal and the
  29-book vocabulary repair. [Dropbox tests](src/dropbox.rs) cover packaging and
  pairing the two parts of large snapshots.
- [Desktop tests](../../src/desktop/sync_backend/tests.rs) cover the wire adapters,
  including a Dropbox upload while settings are still waiting for the UI.
  [Reading history](../../src/reading_stats.rs) covers dated goal reverts and persistence.
- [Android tests](../../android/app/src/nativeReaderTest/kotlin/io/github/caocaochan/hanstat/ReaderNativeTest.kt)
  cover the switches, persisted overrides, custom columns, explicit speed clears and recovery
  without local profiles. Run targeted instrumentation on the scratch package.
- The [phone harness](../../src/desktop/progress_sync_tests.rs) uses a temporary
  desktop profile, a scratch app and ADB forwarding. The [mixed transport test](../../src/desktop/dropbox_tests.rs)
  uses a local Dropbox simulator. After background analysis completes, replay
  should leave existing book files and assets in place.

| Phone scenario | What it exercises |
|---|---|
| `lan_phone_sync` | Pairing, bidirectional transfer, shelf edits, review history, assets and unpairing |
| `lan_phone_replaced` | Following a replacement across devices |
| `progress_pixel_pairing` | Progress exchange through the paired desktop and mobile stores |
| `lan_and_dropbox_with_phone` | Alternating transports, asset deduplication, deletion scope, differently enabled categories, stale goals and sessions, position conflicts, comics and concurrent jobs |

The Android tests use the instrumented scratch build. E-reader flavour checks
on a phone exercise the e-reader code paths without testing physical e-ink hardware.

## Boundaries

Only enabled data is shared. A receiver must see a snapshot containing the edits.
For recovery, update both peers and sync with a device that has the words or can
reconstruct them from its book profiles. For Dropbox, let that device publish
first. Replaying a snapshot must preserve later restores and deliberate removals.
No protocol can recover data absent from every surviving source.

Device credentials, local file paths, caches and layout exceptions remain local.
The e-reader uses its own theme. Positions that require a reader's choice stay
unresolved until that choice is made. Scalar preferences use the newer edit
time. Unstamped defaults do not replace a user's settings.
