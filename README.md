# 夜读

[![Windows](https://github.com/caocaochan/hanstat/actions/workflows/windows.yml/badge.svg)](https://github.com/caocaochan/hanstat/actions/workflows/windows.yml)
[![macOS](https://github.com/caocaochan/hanstat/actions/workflows/macos.yml/badge.svg)](https://github.com/caocaochan/hanstat/actions/workflows/macos.yml)
[![Linux](https://github.com/caocaochan/hanstat/actions/workflows/linux.yml/badge.svg)](https://github.com/caocaochan/hanstat/actions/workflows/linux.yml)
[![Android](https://github.com/caocaochan/hanstat/actions/workflows/android.yml/badge.svg)](https://github.com/caocaochan/hanstat/actions/workflows/android.yml)
[![Flatpak](https://github.com/caocaochan/hanstat/actions/workflows/flatpak.yml/badge.svg)](https://github.com/caocaochan/hanstat/actions/workflows/flatpak.yml)
[![Release](https://img.shields.io/github/v/release/caocaochan/hanstat)](https://github.com/caocaochan/hanstat/releases/latest)

**夜读** (*Yedu*, "night reading") is an ebook reader and book-difficulty analyser for Chinese, Korean, Japanese, English, German, French, Spanish, and Indonesian learners. Drop in `.epub` or `.txt` books to see how hard they are for you, read with pop-up dictionaries and Anki, and track your reading across devices.

*(Formerly called **hanstat** — downloads and some files still use that name.)*

![夜读 Home screen showing the current book, daily reading progress, streak, and recently read books](docs/screenshot.png)

## What it does

- **Know how hard a book is:** Measure your vocabulary coverage, readability, and estimated reading time offline using your Anki decks, HSK/TOCFL/NIKL/JLPT/CEFR levels, or custom word lists, and get a personalised reading path ordered from easiest to hardest. A guided first-run setup lets you choose your languages and opt in to optional segmentation models, starter dictionaries, and fonts.
- **Read comfortably:** Read horizontally, vertically, in Visual Novel mode, or in distraction-free Focus mode with print-grade East Asian and Latin typesetting, downloadable reader fonts, and built-in or custom themes — including Yedu Day & Night and all four Catppuccin palettes.
- **Look up, learn, and listen:** Use Yomitan pop-up dictionaries (with starter packs, nested lookups, pitch accent, kanji entries, German separable verbs & compounds, Spanish enclitics, Indonesian affixes, and noun gender), generated furigana, unknown-word highlighting, lemma-aware search, one-click Anki cards, offline sentence translation, Simplified/Traditional switching, read-aloud audio, and `.mp3`/`.opus` audiobook export with subtitles.
- **Comics (experimental):** Read manga, manhua and webtoons from CBZ, CBR, CB7 and CBT files, folders, websites and Bilibili Manga, and look up words right in the pictures. Text is recognised on your device. Turn it on under **Settings → Comics**. *(Bilibili Manga: Windows and Android.)*
- **Review (experimental):** Study flashcards inside 夜读 with official FSRS-7 scheduling, Anki `.apkg`/`.colpkg` and `.csv`/`.tsv` import & export, one-tap cards from the reader popup (including writing cards with bundled Chinese/Japanese stroke-order guides and per-language decks), chapter preparation, fresh sentences from your books, cards browser & statistics, game controllers, and cross-device sync. Off by default; turn it on under **Settings → Review**.
- **Track your progress:** Automatically time your reading, review session summaries and per-book session history, set daily goals, streaks, and optional break reminders (eyes, posture, water) with reading companions across all seven languages, save words, passages, and bookmarks, and export shareable book and library reports.
- **Built-in catalogues:** Browse and download graded readers and web novels from DuChinese (with reading-fit estimates and chapter audio), Slow Chinese, JJWXC, and 두루책방 (Duru).
- **Sync across devices:** Keep your library, reading progress, sessions, known and saved words, themes, settings, and dictionaries in sync between desktop, Android (phones, tablets, and foldables), and E-Ink devices over your local network or Dropbox.

## Download

- **Windows:** Download [`hanstat-x86_64-pc-windows-msvc.zip`](https://github.com/caocaochan/hanstat/releases/latest/download/hanstat-x86_64-pc-windows-msvc.zip), unzip it, and run `hanstat.exe`. *(SmartScreen may ask you to confirm the first run.)*
- **macOS (Apple Silicon):** Download [`hanstat-aarch64-apple-darwin.zip`](https://github.com/caocaochan/hanstat/releases/latest/download/hanstat-aarch64-apple-darwin.zip), unzip it, and move `hanstat.app` to Applications. *(On first launch, allow it under **System Settings → Privacy & Security → Open Anyway**.)*
- **Linux:** Download [`hanstat.flatpakref`](https://github.com/caocaochan/hanstat/releases/latest/download/hanstat.flatpakref) and open it in your software centre, or run `flatpak install --user https://caocaochan.github.io/yedu-flatpak/hanstat.flatpakref`.
- **Android & E-Ink:** Download [`hanstat-android.apk`](https://github.com/caocaochan/hanstat/releases/latest/download/hanstat-android.apk) for phones and tablets, or [`yedu-ereader.apk`](https://github.com/caocaochan/hanstat/releases/latest/download/yedu-ereader.apk) for E-Ink devices. *(Other Android builds are on the [Releases](https://github.com/caocaochan/hanstat/releases/latest) page.)*

Windows, macOS, and Android update automatically; Linux updates through Flatpak. Updates download only what changed since your version. An optional [Hanstat TTS](https://ankiweb.net/shared/info/194815963) Anki add-on (code `194815963`) lets you reuse 夜读's read-aloud voices on your Anki cards.

## More

- **Full feature history:** [CHANGELOG.md](CHANGELOG.md)
- **Contribute a mascot sprite sheet:** [docs/mascot/CONTRIBUTING.md](docs/mascot/CONTRIBUTING.md)
- **Credits:** macOS font handling and self-updating by [@linlin56](https://github.com/linlin56) ([#1](https://github.com/caocaochan/hanstat/pull/1))

## Licence

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), except the mascot artwork (`assets/mascot/`, `docs/mascot/`), which includes unofficial fan art of 魏无羡 from 墨香铜臭's *《魔道祖师》* and 王林 from 耳根's *《仙逆》*.

Third-party word lists, fonts, and notices are documented in [`data/`](data/) and [`assets/fonts/`](assets/fonts/).
