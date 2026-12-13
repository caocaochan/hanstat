# 夜读

[![CI](https://github.com/caocaochan/hanstat/actions/workflows/ci.yml/badge.svg)](https://github.com/caocaochan/hanstat/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/caocaochan/hanstat)](https://github.com/caocaochan/hanstat/releases/latest)

**夜读** (Yedu, "night reading") is the new name of hanstat. Its files, folders and downloads are still called hanstat.

How hard is this book for you? 夜读 analyses Chinese and Korean `.epub` and `.txt` files using your Anki cards, vocabulary levels and word lists. Its Library keeps each language's collection statistics, reading activity and reading path separate.

Runs on Windows, macOS and Linux. The Mac app's font handling and self-updating are by [@linlin56](https://github.com/linlin56), from [#1](https://github.com/caocaochan/hanstat/pull/1).

![夜读's Home page: the book being read with its cover, chapter, progress and time left, today's reading against the goal with the streak, and the covers of the books read recently](docs/screenshot.png)

## Install

**Windows (x64):** download [`hanstat-x86_64-pc-windows-msvc.zip`](https://github.com/caocaochan/hanstat/releases/latest/download/hanstat-x86_64-pc-windows-msvc.zip), unzip it and run `hanstat.exe`. It isn't code-signed, so SmartScreen may ask you to confirm the first run.

**macOS (Apple Silicon, macOS 11+):** download [`hanstat-aarch64-apple-darwin.zip`](https://github.com/caocaochan/hanstat/releases/latest/download/hanstat-aarch64-apple-darwin.zip), unzip it and move `hanstat.app` to Applications. It isn't notarised: the first time, macOS refuses to open it; go to **System Settings → Privacy & Security** and click **Open Anyway**.

**Linux (x86-64):** install from the Flatpak repository with `flatpak install --user https://caocaochan.github.io/yedu-flatpak/hanstat.flatpakref`, or download [`hanstat.flatpakref`](https://github.com/caocaochan/hanstat/releases/latest/download/hanstat.flatpakref) and open it in your software centre. (If you previously installed the old `.flatpak` bundle, pass `--reinstall` to switch to the repository; your data is kept.) It brings its own CJK fonts. Under Wayland, files dropped on the window don't arrive; use **Add books → From files…**.

夜读 updates itself on Windows and macOS (open **Settings → About & updates** to check now or turn off automatic installation). On Linux, updates arrive through Flatpak (`flatpak update` or your software centre).

The first start downloads the Chinese segmenters (about 80 MB). The first Korean analysis downloads Kiwi CoNg (about 126 MB).

## Use

Choose **Add books → From files…** or drop a book on the window. **Book** returns to the current analysis and **Reader** resumes the last book you were reading. Use **Overview → Analysis options** to change the language, Chinese segmenter, or TXT encoding for just this book. Chinese text is segmented with LTP, Simplified and Traditional alike. High-confidence character names are discovered automatically before Chinese segmentation, idioms count as one word, and fragments, glued names (谢怜道, 木柯跑) and productive non-word combinations (二十三, 轻轻地, 住下来, 脸上) are split cleanly against curated modern dictionaries while genuine book terms stay whole. The tabs show the overview, every character and word with its count, the sections (untick front and back matter), and names the segmenter may have split.

**Sharing a book analysis.** Choose **Overview → Export → Report PNG…** to preview a 3,600-pixel-wide report in any of the four Catppuccin themes. **General** opens by default and counts the selected sections without personal dictionaries, known-word lists or script folding. **Personal** uses your current analysis and adds reading speed, estimated time and, when available, vocabulary coverage, difficulty and unknown words.

**Reading.** **Read** beside a book's title opens it in a paginated reader, horizontal (one or two pages side by side) or vertical on a landscape page: an EPUB with its own layout and pictures, a TXT with its detected chapters as pages and its chapter headings in **Contents**, in the installed fonts you choose. It reopens where you left off, and times your reading: a line under the pages shows the session, characters, speed and time left, **Statistics** has today, the book, a daily goal and streaks, and **Library → Statistics → Reading activity** has a calendar and charts by year, month, week or day. Reading times use your measured speed unless you set one in Settings, where you can also reset all reading stats (a copy of the old ones is kept). Drag to select text and use **Copy** from the right-click menu or press Ctrl+C. Hold Shift over a word to look it up in your Yomitan dictionaries (import and update them under **Settings → Dictionary**). Over the verb of a separable verb written apart, such as 说 in 说了梦话 or 帮 in 帮了我一个忙, the popup shows the whole word (说梦话, 帮忙) first and highlights both parts. The ✓ marks the word known. If you have chosen an Anki deck and mapped at least one field for the book’s language, the card button adds the word through AnkiConnect. Otherwise the bookmark button saves the word locally. Each spelling can be saved once across all books, keeping its first sentence and source book. In the book overview, choose **Export → Saved words CSV** for words saved from that book or **Master word list CSV** for all local saves. Both include the reading, sentence, chapter and separate columns for each dictionary and frequency list.

**Aa** can highlight the words you don't know yet, or every word by its status in Anki, with an underline or a background in the theme's own colours. Ctrl+F searches the whole book: a result opens its page without moving your reading place or stats, and **Back** returns you. With your own Azure Speech key, **Settings → Read aloud** lets you choose an Azure neural voice, or, free and offline after a one-time download, Qwen3-TTS on your graphics card, which needs about 3.6 GB of graphics memory (a 4 GB card is just enough; 8 GB reads fastest). Choose **Play from here** from the right-click menu to start reading aloud at that sentence. The sentence heard is highlighted, the pages turn with it, and while reading you can click a word to jump to its sentence, skip a sentence back or forward (Ctrl+← / Ctrl+→), pause with K, and change the playback speed from 0.5× to 2× without making the audio again. A chapter or the whole book can be made ahead of time.

**Yomitan collections.** In Yomitan, choose **Settings → Backup → Export Dictionary Collection**. On desktop, open **Settings → Dictionary → Import collection…** and select the exported `yomitan-dictionaries-….json`, or drop it onto the window. 夜读 adds dictionaries with terms, frequencies or IPA pronunciations and skips those already installed by title or update URL. Your existing dictionary order and settings stay intact.

**Saved passages and bookmarks.** Select text and choose **Save passage** from the right-click menu, or bookmark your current location from the reader toolbar. Search saved items within the book and add a private note to any item. Open an item to revisit it, then use **Back** to return to your reading place. Saved items are stored on this device.

**Transferring book audio.** Choose **Overview → Export → Book audio package (.hbook)…**. Select whether to include the EPUB or TXT, then choose **Save package…**. On the other device, choose **Add books → Import audio package…**. An audio-only package uses the matching book in your Library or asks you to locate a copy.

**Reader translations.** Right-click a sentence or selection to translate it into English with Hy-MT3-1.8B. The reader downloads the 1.35 GB model on first use and translates offline. Drag the striped corner of the translation popup to resize it. [Tencent model card](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF)

**DuChinese.** Turn on **Settings → System → Enable DuChinese** to browse the catalogue, import books and receive chapter updates. The integration is off by default. Imported EPUBs and their downloaded audio remain available offline. **Add books → DuChinese…** lists graded stories, courses and standalone articles. It shows how much of those on screen or already downloaded you'd know, worked out from your known words; a premium article's is worked out when you ask. **Calculate coverage for entire catalogue…** shows a download estimate and asks before fetching first chapters, accessible articles and future additions. Use **Articles** to include individual readings outside collections. **Import** saves the selected item as an EPUB in your Library, in Simplified or Traditional and optionally with sentence translations and native audio. Sign in with a DuChinese subscription for premium readings. New chapters are added to imported series as they come out, and the book keeps its reading stats and place.

**Slow Chinese (慢速中文).** Choose **Add books → Slow Chinese…** to import an archived podcast transcript and its original MP3 as an offline EPUB. Episodes marked **Sentence sync** use timings bundled with 夜读 when the transcript and recording match the versions used to prepare them. Other recordings play as a single track from the episode title. Select **Transcript only** to skip the audio download. The original material is licensed for noncommercial use. [Slow Chinese archive and credits](https://kitchenknif.github.io/SlowChinese/menu/about.html) · [CC BY-NC-ND 4.0](https://creativecommons.org/licenses/by-nc-nd/4.0/)

**JJWXC (晋江文学城).** Choose **Add books → JJWXC…** and sign in with your JJWXC email and password. If JJWXC asks for an email code or a captcha, the window shows it. Enter a book's ID or its jjwxc.net link and tick the chapters you want. They are downloaded into a formatted EPUB in your Library: cover, title page, chapter headings and each chapter's 内容提要. VIP chapters you have bought are included. Your downloaded books are shown as covers; pick one to add chapters later, and the book keeps its reading stats and place. Your sign-in stays on this computer, encrypted for your account (on Linux, in your keyring).

**What you know.** Click **Vocabulary → Anki**, tick your decks and the field that holds the word: young and mature cards count as known (your collection is only read, never changed). Use **Vocabulary → Vocabulary levels** to select levels (HSK 3.0 of 2025 or 2021, HSK 2.0, TOCFL) or **Vocabulary → Imported lists** to import word lists. Mark single words known with **+** in the Words tab. Review the combined counts under **Vocabulary → Known words** and configure script matching under **Matching rules**.

**Names.** The word counter doesn't know a book's characters, places and made-up terms, so it cuts them apart or glues them to the next word, which fills the word list with fragments and makes the book look harder. The **Name suggestions** tab lists the likely ones with its best guesses ticked: untick any that aren't names and click **Add to names & terms**. Each then counts as one word and is left out of the difficulty, in every book. Add missing names under **Vocabulary → Names & terms**, or click the person button beside a word in the popup dictionary (N).

**Library.** Every book you open is added to **Library**, with its length, the share of running words you know, its difficulty and reading time; click a column to sort. Rows update on their own when what you know changes. Click **✔** in the **Read** column once you've read a book: the most frequent of its words (90% of those it uses 10+ times, adjustable) count as known from then on, and so do words met 10+ times across the books you've read; it leaves the reading path. Untick **Count as known** to mark it read without its words. Review and exclude learned words under **Vocabulary → Words learned from reading**.

**Reading path.** **Library → Reading path** orders the books from easiest to hardest as you learn. In **Learn while reading** you study nothing beforehand: each book teaches the words it uses often (and words met often across books), and the books are ordered so that each one's first chapters are as easy as they can be; a long book that repeats its words counts as easier than its vocabulary size suggests, and the book you're reading comes first. In **Study before each book** it lists the words to study before each book until you know 95% of its running words (or a fixed number), so that they make the next ones easier. Series are read in order, and **💾** saves a book's word list for Anki. Expand **Planning options** for thresholds and lookahead. The learning thresholds are shared with **Mark as read** and **Settings → Reading path**.

**Statistics.** Choose **Chinese** or **Korean** in **Library**. The selection applies to **Books**, **Reading path**, **Collection**, **Reading activity**, and **Vocabulary**. Export an image of the selected collection from **Library → Books → More**.

**Korean books.** Kiwi CoNg counts Hangul syllables and groups inflected words under their dictionary forms. Open **Overview → Analysis options** to override the book's language or choose EUC-KR/CP949 for a legacy TXT. Korean vocabulary settings include the six NIKL curriculum levels. Under **Library → Books → Korean → Graded books…**, browse 두루책방, estimate coverage, or import EPUBs with their original narration and credits.

**Writing style** (optional). Turn on **Rate writing style with a local AI model** in **Settings → Analysis** to rate prose with Qwen3.5-4B through llama.cpp (a 2.7 GB download). Percentiles compare books in the same language. Chinese scores can contribute to difficulty using the weight in Settings. Korean ratings are experimental and shown separately from coverage-based difficulty.

## Anki add-on

[Hanstat TTS](https://ankiweb.net/shared/info/194815963) (code `194815963`) adds word and sentence audio to your Anki cards with 夜读's voices: the local Qwen3-TTS voice, including the voices you designed or imported, or Azure with the key saved in 夜读. Set up a voice in **Read aloud** first; 夜读 doesn't need to be running.

## Command line

```
hanstat-cli file.epub [--language auto|chinese|korean] [--encoding ENCODING] [--anki] [--json] [--library]
hanstat-cli file.txt --language korean --encoding euc-kr --korean-level 3 --json
hanstat-cli --plan [--language chinese|korean] [--target 95] [--study-lists DIR]
```

`hanstat-cli --help` lists every option. On macOS it's `hanstat.app/Contents/MacOS/hanstat-cli`; in the Flatpak, `flatpak run --command=hanstat-cli io.github.caocaochan.hanstat`.

## Data

Settings, the Library (with its own copy of each book, in `books`) and your known words are in `%LOCALAPPDATA%\hanstat` (macOS: `~/Library/Application Support/hanstat`, Linux: `~/.local/share/hanstat`, Flatpak: `~/.var/app/io.github.caocaochan.hanstat/data/hanstat`); the models and saved analyses are there too on Windows and macOS, and in `~/.cache/hanstat` on Linux. [CHANGELOG.md](CHANGELOG.md) describes every feature and change in detail.

## Contributing

Want to contribute a mascot sprite sheet? See [docs/mascot/CONTRIBUTING.md](docs/mascot/CONTRIBUTING.md) for the sprite sheet format and submission steps.

## Licence

Korean curriculum data is attributed to the National Institute of Korean Language in [Korean-curriculum-LICENSE.txt](data/Korean-curriculum-LICENSE.txt). The downloaded Kiwi runtime and model use Apache-2.0. See [Kiwi-NOTICE.txt](data/Kiwi-NOTICE.txt) for credits and [Duru-catalogue-NOTICE.txt](data/Duru-catalogue-NOTICE.txt) for the graded catalogue's sources.

MIT or Apache-2.0, at your option, except the mascot's pictures (`assets/mascot/*.png`, `docs/mascot/*.js`): unofficial fan art of 魏无羡 from 墨香铜臭's 《魔道祖师》, which this licence doesn't cover. Bundled data: OpenCC (Apache-2.0); jieba dictionary (MIT); general-language headwords from [CC-CEDICT](https://cc-cedict.org/wiki/), CC BY-SA 4.0 (see `data/CEDICT-LICENSE.txt`); idiom and word headwords (no definitions) from 新华成语大词典, 汉语成语源流大辞典, 现代汉语规范词典, 现代汉语词典 and 國語辭典簡編本 (see `data/Headwords-LICENSE.txt`); HSK list from the official syllabus via [ofou/hsk](https://github.com/ofou/hsk) (MIT); 2021 HSK 3.0 list from [GF 0025-2021](http://www.moe.gov.cn/jyb_xwfb/gzdt_gzdt/s5987/202103/t20210329_523304.html) via [ivankra/hsk30](https://github.com/ivankra/hsk30) (MIT, see `data/HSK-LICENSE.txt`); HSK 2.0 (2012) lists from [hskhsk.com](https://github.com/glxxyz/hskhsk.com) (MIT, see `data/HSK20-LICENSE.txt`); TOCFL list from [SC-TOP's 華語八千詞表](https://tocfl.edu.tw/tocfl/index.php/exam/download) (free download, no licence stated; only the words are bundled); separable verbs from [Wiktionary's Chinese separable verbs](https://en.wiktionary.org/wiki/Category:Chinese_separable_verbs), CC BY-SA 4.0, and the HSK 3.0 words written with ∥ (see `data/separable-words-LICENSE.txt`). Downloaded models: [LTP](https://huggingface.co/LTP/legacy) is free for research and individual use (commercial use needs a licence from HIT-SCIR); for writing style, [Qwen3.5-4B](https://huggingface.co/Qwen/Qwen3.5-4B) (GGUF by [Unsloth](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF)) is Apache-2.0 and [llama.cpp](https://github.com/ggml-org/llama.cpp) MIT. Book titles in exported images: [LXGW WenKai](https://github.com/lxgw/LxgwWenKai) Medium 1.530, bundled, SIL OFL 1.1 (see `assets/fonts/LXGWWenKai-LICENSE.txt`). Interface text on macOS and Linux: [Inter](https://github.com/rsms/inter) 4.1, bundled, SIL OFL 1.1 (see `assets/fonts/Inter-LICENSE.txt`). Fonts in the Linux Flatpak: [Noto Sans CJK](https://github.com/notofonts/noto-cjk) and [Plangothic](https://github.com/Fitzgerald-Porthmouth-Koenigsegg/Plangothic-Project), both SIL OFL 1.1.
