# Yedu icon sets

[Reed](reed/README.md) contains the shared interface icons for desktop and Android. The other folders contain launcher artwork.

**Default** is Yedu's original book and firefly, built into every package. The other designs can be chosen in the app. **Blossom Lake** is the branch-free version with the summit centred above the spine.

![Default, Moonrise, Echo, Rooftop and Blossom Lake at desktop and launcher sizes](preview.png)

The top row shows the desktop tiles. The middle row shows the macOS and small desktop icons. The bottom row simulates Android's circular mask in colour and monochrome.

## Files in each folder

| File | Use |
| --- | --- |
| `icon.ico` | Windows shortcut or executable icon. Contains 15 sizes from 16 to 256 px. |
| `icon.png` | Rounded 256 px tile, identical to the largest PNG inside the ICO. |
| `hanstat.icns` | macOS bundle icon with standard and Retina representations up to 1024 px. |
| `linux/hicolor/` | Linux icon theme tree with 10 sizes from 16 to 512 px, using Yedu's application ID. |
| `android/res/` | Android launcher resources with adaptive colour and monochrome layers plus five density-specific fallback icons. |
| `square-512.png`, `square-1024.png` | Opaque square exports for tools and stores that apply their own mask. |
| `source.png` | Original 1254 × 1254 artwork. |

## Yedu build paths

Each design can be chosen in **Settings → Appearance → App icon**. The files are used as they are; nothing is generated from them.

| Platform | Default (built into the package) | Another design (applied by the app) |
| --- | --- | --- |
| Windows | `default/icon.ico` is the executable's icon resource 1 ([build.rs](../../build.rs)): Explorer, shortcuts and the window class. | Its `icon.ico` is embedded as resource 2–5; [app_icon.rs](../../src/desktop/app_icon.rs) sets it as the window's big and small icon (title bar, taskbar, Alt+Tab). |
| macOS | `default/hanstat.icns` is the bundle's `Contents/Resources/hanstat.icns` ([bundle.sh](../../macos/bundle.sh)). | Its `hanstat.icns` is copied to `Contents/Resources/icons/<folder>.icns` and set as the running app's Dock icon. |
| Linux (Flatpak) | `default/linux/hicolor/` is installed to `/app/share/icons/hicolor` ([manifest](../../flatpak/io.github.caocaochan.hanstat.yml)). | Its `linux/hicolor/` PNGs are embedded and written to the user's `~/.local/share/icons/hicolor`, which launchers read first (the manifest grants `xdg-data/icons`). Default removes them. |
| Android | `default/android/res/` via the `AppIconDefault` launcher alias. | Every `android/res/` folder is a resource directory ([build.gradle.kts](../../android/app/build.gradle.kts)); each design is an activity-alias in [AndroidManifest.xml](../../android/app/src/main/AndroidManifest.xml), switched when the app leaves the screen ([AppIcons.kt](../../android/app/src/main/java/io/github/caocaochan/hanstat/AppIcons.kt)). |

`icon.png` is the preview in the desktop setting. A new design needs a folder with all of these files, an `AppIcon` variant in [settings.rs](../../src/settings.rs), and matching entries in `build.rs`, `app_icon.rs`, `macos/bundle.sh`, the manifest and `AppIcons.kt`.

| Folder | Android resource |
| --- | --- |
| `default` | `@mipmap/yedu_default` |
| `moonrise` | `@mipmap/yedu_moonrise` |
| `echo` | `@mipmap/yedu_echo` |
| `rooftop` | `@mipmap/yedu_rooftop` |
| `blossom-lake` | `@mipmap/yedu_blossom_lake` |
