# sudachi.rs, vendored

- Source: https://github.com/WorksApplications/sudachi.rs, tag `v0.7.0`
  (commit `5de0410b`). Licence: Apache-2.0 (`LICENSE`).
- Copied: `sudachi/src` and `resources` (the default settings and character,
  unknown-word and rewrite definitions, built into the crate). `sudachi/Cargo.toml`
  is rewritten without workspace inheritance, dev-dependencies, benches or tests.
- Why vendored: v0.7.0 does not build for Android or 32-bit targets, and it is
  not on crates.io.

## Changes from upstream (both from upstream PR #358, open since 2026-07-31)

1. `sudachi/src/plugin/loader.rs`: `target_os = "android"` joins the targets
   whose plugin DSO name is `None`. Without it no `make_system_specific_name`
   exists on Android (E0425).
2. `sudachi/src/util/fxhash.rs`: `SEED` defined for 32-bit pointers, so
   armv7 builds (E0425 without it).

## Updating

When upstream releases a version with PR #358 (or its equivalent) merged, point
`crates/analysis/Cargo.toml` back at the git tag and delete this folder. To take
a newer upstream before that, copy `sudachi/src` and `resources` again and re-apply
the two changes above.
