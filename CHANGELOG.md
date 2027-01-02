# Changelog

## [Unreleased]

### Added

- **Matcha Linen and Apricot Tea** are two new light themes on desktop and Android. Choose either for the app, the reader or both.

## [2027.01.02.01] - 2027-01-02

Your Library is analysed again once after this update.

### Added

- **Android e-readers: Kiwi Korean and Sudachi Japanese models:** e-readers with at least 4 GB of RAM can now opt into the Kiwi Korean morphological analyser (lower-RAM devices show a clear notice), and all e-readers can now use the Sudachi Japanese dictionary.
- **Configurable session merge gap and optional idle pause,** on the computer and Android (including sync): choose whether nearby sessions of the same book merge and set the maximum gap (1–120 minutes), or turn off idle auto-pause so the reading timer keeps running until you pause or leave the reader.
- **E-reader bold enhancement in presets and per-book settings:** on e-reader builds, bold enhancement is saved in reader presets and per-book layouts, and preserved cleanly when syncing through the computer or standard Android builds.

### Changed

- **Lower memory use and on-demand loading for Kiwi, Sudachi and OCR,** on the computer and Android: at most one Kiwi, Sudachi or PP-OCR model stays loaded at a time, models load on demand instead of at startup and unload automatically when idle or in the background, and batch analysis/review loops reuse the loaded analyser instead of rebuilding it repeatedly.
- **Faster position sync without reopening books,** on the computer and Android: Wi-Fi and Dropbox sync now cache passage anchors and relocate reading places lazily when you open a book rather than parsing book files during sync.
- **Better Korean dictionary lookups and contracted pronoun traces,** on the computer and Android: dictionary senses within each glossary are ranked by Yomitan score so common meanings appear first, contracted pronouns (such as 내→나, 네→너, 제→저, 내가/내게, 누가→누구, 그게→그것) display their contraction breakdown and keep base-lemma highlighting, and Korean curriculum word lists parse homonym-numbered and dual-POS entries accurately (recreate any existing Korean NIKL level goal in *Progress* to use the cleaned list).

### Fixed

- **E-reader reading timer keeps accurate time across CPU sleep,** and reading session end times reflect when reading actually ended on the computer and Android.
- **Deleted books keep their titles in *Progress*:** books removed from the Library still display their title with a *(not in Library)* indicator and no broken open/continue buttons, and their saved title is cleared if you delete their reading statistics.
- **Synced reader fonts stay intact before they are installed:** missing synced fonts are preserved in presets and sync instead of being overwritten by a local fallback, fall back cleanly while rendering, and take effect automatically once installed.
- **Boox e-ink refresh and bold rendering:** EPD refresh modes sync across both the app and reader views, restore the initial app refresh mode when reset to default, trigger a clean repaint after dismissing the dictionary popup, and apply bold stroke consistently to vertical TCY and emphasis marks.
- **Computer: fixed layout wrapping overflows** in the Review `+` popup controls and Appearance settings.

## [2027.01.02.00] - 2027-01-02

Your Library is analysed again once after this update.

### Added

- **Remove first-line paragraph indent,** on the computer and Android (including e-readers, presets and sync): turn on *Remove paragraph indent* in reader settings to remove first-line indentation on new paragraphs across all languages.
- **Exported EPUB copies keep your cover and edits,** on the computer and Android: saving an EPUB copy now embeds your chosen cover image (or generated title card) along with your edited title, author, series and volume, while leaving the Library's own file unchanged.
- **Computer: all modal dialogs are resizable,** with layout and scaling overflows fixed across modals, drawers, menus and views.
- **Android: Material 3 predictive-back gestures,** with interactive scaling and sliding transitions when swiping back between screens.

### Changed

- **Language menus and settings focus on your studied languages,** on the computer and Android (including e-readers): language pickers, filters, shortcuts, catalogues, sample books, Setup Wizard steps and Review, Anki, Audio, Dictionary, Analysis, Reader and Storage settings now show only the languages you study (plus any language you already have books or data for). Existing Libraries without a saved language list pick up their languages automatically on startup. All mascots remain selectable in every language, with your studied languages listed first.
- **Android: tabs, segmented controls, dropdowns and filter chips** now follow Material 3 styling consistently across the app.

### Fixed

- **Korean highlighting without the Kiwi model recognizes conjugated words and particles:** on e-readers and devices without Kiwi loaded, vocabulary highlighting now deinflects Korean verbs and adjectives and strips common particles, plurals, contractions and copula forms so words you know from Anki or your word lists are no longer marked unknown.

## [2027.01.01.02] - 2027-01-01

### Changed

- **Reading places follow the device you read on last, with *Go back*:** when two devices read on from different places in a book without syncing in between, sync now moves to the later place automatically (and the opening page of a book gives way to a real place). The place left behind is kept for 30 days under *Moved by another device* in Sync on the computer and Android, where *Go back* returns to it and shares it with your other devices.
- **Much higher sync limits and long notes preserved:** Wi-Fi and Dropbox sync now carry up to 20,000 books, 200,000 reading sessions, 500,000 vocabulary entries, 1,500,000 read-book words, and notes, saved passages and custom columns up to 256 KiB each (up from 4 KiB), while staying compatible with older versions. If a Dropbox snapshot still hits its size cap, 夜读 now says what was left out.
- **More settings sync between the computer and Android:** quote picture options, mascot night-mode minutes, shuffle interval and Home position, Visual Novel mode settings, per-book backgrounds and gate positions, per-language read-aloud voices and speeds, reading plan options, reader bottom bar, Anki highlight statuses, Latin hyphenation and Korean indentation modes, built-in vs custom per-language fonts, popup colour palettes, and per-book Chinese segmenter choices.

### Fixed

- **Devices keep and relay each other’s settings across three or more devices:** a computer or phone now passes on phone/e-reader layouts, Android shortcuts, per-book Traditional Chinese choices, read-aloud speeds for other languages, and the order, enabled state and folded state of dictionaries not installed on that device.
- **Review cards sync converges cleanly after deletions:** decks, notes and note kinds still referenced by a surviving card are preserved or restored on both devices regardless of sync order.
- **Hidden books stay hidden from *Recent* when synced places arrive,** because synced places keep the time they were read instead of stamping the sync time.
- **Per-book reader presets no longer overwrite global reader defaults during sync or backup,** and Visual Novel per-book backgrounds and gate positions follow a book when its file is replaced.
- **Dropbox sync retries failed saves instead of skipping past them,** and Android writes sync state files atomically and wakes sync when standalone settings change.

## [2027.01.01.01] - 2027-01-01

Your Library is analysed again once after this update.

### Fixed

- **Pages that were blank since 2027.01.01.00 show their text and pictures again,** on the computer and Android. All 두루책방 readers were affected, and other books that lay out text with CSS tables could miss a passage. The book files are fine and do not need to be downloaded again. Links to a row of a table find it again too.
- **Computer: text in tables is no longer cut off at the side** where the book indents it, and a cell with a border of its own no longer gets a second box inside.
- Vocabulary sync now carries words learned across several books, even when those books are missing from the receiving Library. Update both devices and sync with the device that has the words. With Dropbox, let that device upload first. Existing read marks do not need to be changed.
- Fixed read flags overwriting learned words, restored words being excluded again, and changes to levels, names and imported lists failing to reach other devices. Android now counts Traditional and Simplified variants together in Learned when script matching is enabled.
- Both apps now check that both Dropbox sync files fit before publishing them and warn when the files come from different syncs. Previously an oversized second file could be silently skipped.
- LAN and Dropbox now preserve more edits when devices reconnect, including cleared reading speeds and book corrections, reverted goals, hidden books, renamed columns, notes and catalogue metadata. A computer receiving settings from Dropbox now forwards the accepted values to other devices in the same upload.
- Android now shares pitch colours, Latin hyphenation, optical margins and mascot changes. The desktop LAN receiver respects the choice to keep screen-specific layout settings local.

## [2027.01.01.00] - 2027-01-01

Your Library is analysed again once after this update, because names are now counted the same way in synced and local analyses.

### Added

- **Book analyses sync between your devices,** by Wi-Fi, Dropbox and backup. A book that one device has analysed with a full language model does not have to be analysed again on the next one, and the better analysis always wins. Your own names, the recommended ones and reviewed words count in a synced analysis as they do in a local one. Analyses of deleted books are removed, also from Dropbox.
- **Words you know from Anki sync too,** for each language, so a device without Anki counts them. *Clear synced* removes them for good, until Anki itself reports new ones.
- **Remove a single reading session,** in *Progress*, on the book's page and in the session summary, on the computer and Android. The book, your place and your vocabulary stay as they are.
- **Delete saved passages and notes** where they are listed, on the computer and Android.
- **Footnotes open in a card over the page,** on the computer and Android. It uses the reader's font and script, its words can be looked up and selected like any others, and it closes when you turn the page. On e-readers a long note has pages. *Go to note* jumps to it in the book.
- **Tables are real tables on both apps:** columns as wide as their text needs, images and readings in the cells, and text you can look up, select, highlight and search. Long tables go on over several pages, with their header row on each.

### Changed

- **More of a book's own design is kept,** on the computer and Android: drop caps, kept-together blocks, ornamental breaks, list markers and indents, quotation marks, `text-transform`, image sizes, and line art that turns light on dark themes. Text in SVG pictures is drawn too.
- **Notes hidden in the book's pages are no longer shown twice.** Places and saved passages in such chapters are found by their text, also when another device has an older version. A bookmark there can be a few words off, once.
- **Chinese typesetting** follows CLREQ more closely in pages and in *Vertical*, with emphasis marks and pinyin in the right place.

### Fixed

- **Images on the computer take the room they need,** so the text below one is no longer cut off.
- **Books with side margins of their own are justified again.**
- **Even word spacing in justified English, French, German, Spanish and Indonesian text:** no more lines with squeezed spaces beside lines with wide ones.
- **No paragraph leaves a single line** at the foot or top of a page, on the computer and Android, and no single column in *Vertical*.
- **Small pictures stand in their line** as a character does, for example note marks and rare characters drawn as pictures. They were put above or below the paragraph.
- **Pictures keep the side margins** of the part of the book they are in.
- **Android: a page with only a picture** in *Vertical* could be skipped when turning pages. It is shown now.
- **Linked images** open their note or place, in every layout.
- **Deleting a note you are editing asks first without losing the text,** if you then cancel.
- **Computer: Add Font** no longer closes 夜读, author's notes have their bar again, and centred chapter headings are centred.

## [2026.12.31.01] - 2026-12-31

### Added

- **Gongzicp (长佩文学) catalogue,** on the computer and Android. Sign in with WeChat QR, the Changpei app or your account password, look up a novel by link or CP number, browse its volumes and chapters with Free, VIP and Owned labels, and download free and owned VIP chapters as an EPUB with optional author's notes and blank lines. Updating a novel you already have keeps your place, notes and statistics.
- **Myrics (米國度) catalogue,** on the computer and Android. Sign in with your email and password, look up a novel by link (including mirror domains) or number, browse chapters with Free, Owned, Paid and 18+ labels, and download free and owned chapters as an EPUB. Unbought paid chapters are never fetched or auto-purchased, and updating an existing novel keeps your place, notes and statistics.
- **Export most widespread unknown words,** on the computer and Android. Under *Library → Statistics*, save the list as `.csv` (rank, word, levels, books and count) or `.txt` (one word per line).

### Fixed

- **Flashcards and Anki exports no longer repeat the headword** or include hidden dictionary elements and internal `non-lemma` tags in the definition, and a single-dictionary main definition leaves out the dictionary title.
- **External links in dictionary entries stay clickable** in the reader popup and on review cards on the computer and Android, opening in your browser instead of starting a word lookup.

## [2026.12.31.00] - 2026-12-31

### Added

- **Replace file…: another file for a book, with its whole history,** on the computer and Android. For a better version of a book you already have, for example one whose chapters had strange characters: choose it in the book's menu or on its page, and pick any EPUB or TXT, whatever its title. 夜读 compares the two texts first and shows how much of the old text is in the new file, where your place will be and how many of your notes were found. Reading time, dates, statistics, notes, read mark, title, cover, series, custom fields, reader settings and read-aloud audio stay with the book. If the file is in your Library as a book of its own, the two become one. A book marked as read keeps the known words it gave you, unless you turn on *Update the known words from the new file*. Your other devices follow at the next sync. Comics can't be replaced yet.

### Changed

- **The setup wizard asks about comics too,** on the computer and Android: a new step turns on the *Comics* tab, as *Cards & Sync* does for *Review*. Both stay off unless you choose them. The question about flashcards that came up once after an update is gone; the switch is in *Settings → Review*.
- **Your place and notes follow the text, not the chapter number,** when a book gets another file: with *Replace* for a file that is already in the Library, with a new edition from Du Chinese, and when another device replaced it. A new title page or a chapter put back no longer moves them to the wrong spot.
- **Android: a new Du Chinese edition replaces the old one** and takes its history, as on the computer. Until now both stayed in the Library.

### Fixed

- **Android: replacing a book lost some of what belonged to it.** Notes in chapters behind the end of the new file were deleted, read-aloud audio too, and *Progress* no longer knew the lookups and texts of the old file. 夜读 repairs the link to *Progress* for books you replaced earlier; deleted notes can't be brought back.
- **Highlights on the computer sit on the right words.** In chapters with headings a saved passage could be marked some words too early or too late, and one made on the computer appeared in another spot on Android, or the other way round. Highlights you made earlier are now shown where their text is.
- **Your place syncs to the right words from *Scroll* and *Vertical*.** On the computer these two layouts stored another number than the pages, so your phone opened the book too far along in the chapter, often at its end. The same happened with English and other Latin-script books in every layout. Changing the layout now keeps your exact place, and bookmarks land on the right words in every layout. Places you saved earlier are put right when you next open the book on the computer.
- **Going back to the first file of a replaced book** no longer confuses sync, once all your devices have this version.
- **JJWXC: VIP chapters no longer miss pieces of sentences,** on the computer and Android. JJWXC keeps some of a VIP chapter's text in the page's styles instead of its text, so a few clauses in each chapter were gone. 夜读 now puts them back in their place. It could also miss the author's note of a VIP chapter when the page was slow. **For books you already have,** look the novel up in the JJWXC window and choose *Repair … chapters*: the VIP chapters are downloaded again, and your place and highlights stay on the same words. Free chapters were never affected.
- **JJWXC: the author's blank lines are kept,** on the computer and Android. Many authors write in groups of short lines with a blank line between them; 夜读 dropped it, and the groups ran together. Author's notes keep theirs too. In chapters with a blank line after every paragraph they are only spacing and stay out. If you prefer the text without them, turn off *Blank lines* (*Keep the author's blank lines* on Android) in the JJWXC window; each book keeps its own choice. A book you already have stays as it is until you turn them on: its chapters are then downloaded again, and your place, notes and statistics stay. On the computer the pages show the gaps; *Scroll* and *Vertical* do not yet.
- **Review: an exported deck can always be imported again,** on the computer and Android. If a note had several cards and 夜读 had made many cards at once, as *Prepare chapter* does, importing the file could stop with “UNIQUE constraint failed”.
- **Words cut by the end of a page.** On the computer, a word that began on one page and ended on the next was taken for two, as 지금 for 지 and 금: the popup did not find it, and *Highlight words* marked the pieces. Lookups, word marks and search now see the whole word, in every language and also in visual novel mode.

## [2026.12.30.03] - 2026-12-30

### Added

- **Windows: 夜读 says when the firewall keeps your phone out.** If Windows Firewall blocks 夜读, the phone or e-reader only says that the computer did not answer. *Sync* on the computer now tells you, and *Allow 夜读* fixes it after Windows has asked for permission. Only devices on the same network are let in. The message on Android mentions the firewall too.

### Changed

- **Two mascots have new names,** on the computer and Android: Zhaoye is now Hua Cheng, and Yunjian is now Xie Lian, also in their chibi versions. If you chose one of them, it stays chosen.

### Fixed

- **"Follow app theme" uses the app's theme.** On the computer the book's pages took the Catppuccin colours, light or dark, whatever theme the app had. With Yedu Day or Yedu Night, Catppuccin Frappé or Macchiato, they now match it.
- **Read aloud panel: the *Audiobook…* button** no longer sticks out of the panel.
- **Seasonal hats fit every mascot,** on the computer and Android. They have the size of each mascot's head, sit on it instead of above it, and move with it when the mascot cheers. The blossom, lotus and maple pins are in the hair, no longer beside it.

## [2026.12.30.02] - 2026-12-30

### Added

- **Seven new Chinese mascot designs** on desktop and Android. Choose Wei Wuxian with his flute, Lan Wangji with his guqin, Hua Cheng with his lantern or Xie Lian with his crane. All four have regular and chibi versions and five voice lines of their own. The chibi designs are WWX Chibi, LWJ Chibi, Hua Cheng Chibi and Xie Lian Chibi. If you chose Flute, you’ll now see WWX Chibi in its place.

### Changed

- **Updates download only what changed.** From the release after this one, an update from the version before is a few MB instead of the whole app: in tests with past releases, about 5 MB instead of 124 on Android and 13 instead of 110 on Windows. macOS gets the same, and Linux through Flatpak. The last 10 releases get such a small update. If one can't be used, 夜读 downloads the whole app as before. **This release itself is still a full download.**
- **Small updates are ready when 夜读 asks.** With automatic updates on, they are downloaded in the background, except on a metered connection, and you only confirm the installation. A full download still starts only when you ask for it.
- **Android: updates install after one tap.** On Android 12 and later 夜读 installs its own updates without the system's question, once you have allowed it to install apps. It saves your place and closes for the update; then Android or a notification opens it again. On devices that only let app stores install apps, such as with Advanced Protection on, 夜读 now says so.
- **E-reader edition: starts and opens books much faster.** With *Open last book on start*, the page is there in less than half the time, without an empty "Loading…" page first. Home appears once, complete, where its covers, goal card and coverage used to come in one after another, each with a screen refresh. Opening a book from Home and the first dictionary lookup are faster too.
- **Chinese idioms are found faster and with less memory,** on the computer and Android. Libraries are analysed again once after the update.
- **Korean: Kiwi 0.26.0,** on the computer and Android, with better analysis and fixes for memory errors. If you already use the Korean model, 夜读 downloads the new one by itself after the update (98 MB on Android, on a connection without a data limit such as Wi-Fi; about 140 to 175 MB on the computer) and then removes the old one. Korean books are analysed again once.

### Fixed

- **Linux: titles in the wrong typeface.** Titles and other text in the built-in LXGW WenKai appeared in a plain system font.
- **Android: a book that crashes the app while it is analysed no longer does so on every start.** It is left out after the first time, and *Reanalyse* in the Library tries it again. *Copy diagnostics* now also says where in native code a crash happened (Android 12 and later).
- **Android: Korean analysis could crash the app** when names were changed while a book was being analysed.
- **"The Dropbox sign-in has expired" although it hadn't.** On the computer, *Show the list* under *Books in Dropbox* always said so. On the computer, Android and e-readers, a sync that had dictionaries to upload could stop with the same message. You don't need to sign in again. Only if you do, 夜读 can show the name of the Dropbox account and ask before dictionaries take up more than half of the free space.

## [2026.12.30.01] - 2026-12-30

### Fixed

- **Android: 夜读 crashed when a book was opened** or a review was started in 2026.12.30.00, on phones and e-readers. Release builds are now checked for this kind of fault before they are published.
- **Android: read aloud keeps playing in the background,** with the screen off or another app open, and has controls in the notification. Android used to stop it after about 10 seconds.
- **Android: the card at the end of a chapter or book** is no longer covered by the bottom bar.
- **Android: failures that were passed over in silence** are now shown where you would miss something, such as when Dropbox sync could not take something over or an edit could not be undone. The safety copy made before reading statistics are reset is now complete, and nothing is reset without it.
- **Pre-generating audio with the local voice stopped at the same place in a chapter every time.** Some passages make the voice run on without an end. Such a passage is now read sentence by sentence, as normal playback does, and a sentence that still fails is skipped and counted instead of ending the whole job. Error messages in the Read aloud panel are no longer cut off.
- **Pre-generating with the local voice uses *Parallel batch* as meant.** It now reads that many passages at once, where it used to read one after another. Passages follow the paragraphs of the book. While you listen to the local voice, one place stays free for it.
- **Android: "Update" in reader presets could overwrite the wrong preset.** Each book now remembers which preset it uses, also after a restart, and "Update" changes that one. It isn't offered for a book that uses no preset or a deleted one. On e-readers the button names the preset it changes. Books changed before this update show no preset until you choose one again.
- **E-reader edition: leaving and entering full screen.** An icon in the status bar now shows how to leave full screen, and when no status bar can be tapped, a button at the top right does it. The bottom toolbar has a new full-screen button.
- **E-reader edition: settings and panels no longer flash as one long page** before their tabs appear.
- **Android: "Edit goal…" and the Anki shortcut on Home** open their settings page at the top, not where it was last scrolled to.
- **E-reader edition: rotating the device** and back returns to the same page of settings and other paged screens. It could end up a page earlier each time.

## [2026.12.30.00] - 2026-12-30

### Added

- **Reader presets**, on the computer, Android and the e-reader edition. Save named sets of font, size, spacing, layout and optional colour theme, switch between them, update a preset from your current settings, tag presets by device and pin a preset to a specific book. Presets and book links sync over Wi-Fi and Dropbox and are included in backups.
- **Pronounce word in the dictionary popup**, on the computer, Android and the e-reader edition. Tap the speaker button beside a word to hear it with your chosen Read aloud voice (using the kana reading for Japanese). It can also be hidden under popup controls.
- **E-reader edition: Read aloud.** Books and looked-up words can now be read aloud on e-readers, using Device TTS or Azure Speech from Voice settings.
- **E-reader edition: open the last book on start.** A new toggle in E-Ink settings (off by default) goes straight to the reader at the book and page where you left off when the app starts.
- **Statistics and charts:** choose which day the week starts on (synced across devices and used in statistics, calendars and weekly views), pick a *Custom* date range in reading statistics, and switch reading charts between *Time* and *Characters* (or words). Charts across Reading, Progress, Book and Review now show clearer axis and value labels.

### Changed

- **Vocabulary lists on the computer and Android.** Known, Saved and Names views now use scrollable lists instead of large walls of word chips, with sorting, bulk selection and undo.
- **Android: fullscreen reader bars fade in and out as overlays** without shifting or reflowing the page text, in both books and comics.
- **Filled active bookmark icons.** Saving a word and bookmarking a page now fill their icons so active bookmarks stand out clearly, especially on black-and-white e-ink screens.

### Fixed

- **Android: writing-style ratings from the computer counted too much or too little in a book's difficulty.** The weight was applied twice. Difficulty now matches the computer, also after the weight is changed there, and a phone no longer sends the computer a weight of its own.
- **Korean: names already known to Kiwi** can now be added as user words without error, and editing Korean names refreshes book analysis straight away. Libraries are analysed again once after the update.
- **E-reader edition: exact page counts in the dictionary popup.** The approximate `~` prefix is gone and dictionary headings stay together with their definitions.
- **Progress: *See all* jumps and loading.** *See all* buttons now jump straight to the matching list instead of the top of the screen, expanding rows no longer reloads the whole tab, and overlapping loads no longer race on the computer or Android.

## [2026.12.29.02] - 2026-12-29

### Added

- **Indonesian**, on the computer and Android, as the eighth language.
  - Words are recognised with their prefixes, suffixes and doubled forms. All forms of a verb count as one word: *dibaca* and *bacalah* are *membaca*. *Pembaca* and *bacaan* stay words of their own.
  - The dictionary popup finds the base word, words of several parts such as *rumah sakit*, and the pronunciation of *e*. Settings offer Indonesian–English, Indonesian and pronunciation dictionaries from Wiktionary.
  - Vocabulary levels, word highlights, names, search, statistics, reading goals, Anki cards, translation and style ratings work as for the other languages.
  - Words are hyphenated by the official spelling rules (EYD V).
  - Books can be read aloud with Azure and system voices.
  - Six mascots speak Indonesian, in the break reminders, too.
- **Two more fonts for books in Latin letters, Amaron and Libron**, on the computer and Android. Both are made for e-readers by Nico Verbruggen. Amaron is a wide slab serif, Libron a calm, neutral serif. They have their own italic, bold and bold italic.

### Changed

- **Books in Latin letters are counted in words** in the Library, on Home, in Progress and in exports, on the computer and Android. Before, some of these places showed characters. Libraries are analysed again once after the update.

### Fixed

- **A book in a language 夜读 does not know was analysed as Chinese.** It is now refused with a message that says so.
- **Computer: page breaks in books with Latin letters** no longer leave one line of a paragraph alone or end a page on a hyphen where that can be avoided, and the book's own space above a paragraph is kept.
- **Word history: false entries from slow starts on Android are removed.** All known words could be recorded as gone and back again. The clean-up runs once by itself after the update.
- **Android: a font chosen in the first setup** is now the one your books open in.
- **Android: italic text used slanted upright letters** even when the chosen font has a real italic. It now uses the font's own italic and bold italic.
- **Computer: the margins, indents and quote style of an EPUB paragraph could land on the wrong paragraph** in chapters with headings.
- **Computer: a downloaded font could show as another font** right after you chose it, until the next start. The list of fonts now shows samples in the downloaded fonts themselves, too.
- **Computer: looking up or selecting text in a paragraph that runs over two pages could highlight the wrong part.**
- **Dictionary entries**: the dot of "10." no longer drops to a line of its own on desktop, a list inside a list lines up with the text it belongs to, wrapped lines on Android start exactly under the first one, and entries of more than 400 lines are no longer cut off.
- **E-reader edition: only black and white, no grey any more.** In the fast refresh modes of many e-readers grey turns into dots or leaves traces. In the calendars and heat maps of Home, Journal, Progress and Review a square grows with the day. Lines of a chart have different dashes, its bars and parts different patterns. Tiles, labels, menus and dialogs have an outline, dialogs no longer turn the page behind them grey, and what is selected is filled or has a thicker one. Only buttons that cannot be used at the moment stay grey.
- **Android: two levels could have the same colour** in the level bar of a book, and a level could change colour from book to book. On e-readers all levels were black; each now has its own black-and-white pattern, and so do the parts of *Running words breakdown*. The picture of a book's report names every level; it stopped after six.
- **The font samples of Source Sans 3 and Noto Serif KR were too thin**, and several Japanese and Korean fonts had no sample.

## [2026.12.29.01] - 2026-12-29

### Added

- **Change the cover of a book or comic**, on the computer and Android. Use a picture of your own, paste one you copied, take a picture from the book or a page of the comic, or show a card with the title. *Find online* opens a search for covers in your browser. Move and zoom the picture to choose the part you see, or show all of it. Pictures from chapters and pages you haven't read stay hidden until you ask for them.
- **Edit book:** change a book's title, author, series and volume in one place, together with the cover. It opens from the book's menu and its page. The book file is never changed, and what the file says is one click away. Comics have an author now too, under *Details*.
- **Library: a column for the author**, which can also sort the books.
- Covers, titles and authors you chose are synced over Wi-Fi and Dropbox and are part of backups. A backup that holds cover pictures needs this version or a newer one to restore.
- **Choose what the dictionary popup shows**, on the computer and Android. Each button and detail can be hidden, alone or as a group: marking and saving words, cards, readings, tags, examples, notes, sources, read aloud, help and the resize handle. *Show all* brings everything back. On the computer it is under *Settings → Dictionary → Controls*, on Android under *Settings → Dictionaries → Popup → Customize popup*. The choice stays on the device, and hidden buttons keep their keyboard shortcuts.
- **Android: *Mark as read* at the end of a book in every reading mode**, not only in Visual Novel. In pages it shows under the text of the last page. If the page is full, turn once more to see it. When scrolling it is at the bottom, where *Next chapter* is in other chapters.

### Changed

- **E-reader edition: a clearer dictionary popup.** A word with several readings is one entry, with each reading beside its definitions, and a dictionary has one heading instead of one per reading. Read aloud, the page arrows and the tools share one bar at the bottom. The popup can be up to about half the screen high.
- **Library on the computer: *Unread* now shows only books you have not started**, as on Android. Books you have started are under *In progress*, and books read to the end are under *Read*, even when they are not marked as read.

### Fixed

- **A book finished on one device stayed unfinished on the other.** The place in the book was synced, but not that it was the last page, so a book read to the end on the phone showed 99% or less on the computer. Books you have already finished are corrected with the next sync; both devices need this version. Known words still change only when you mark a book as read.
- **Android: a book of many short chapters counted as finished when its last chapter began.** That now takes the last page.
- **A title that came by sync could go back to the old one** when the book was analysed again.
- **Changes to a book made on the phone did not reach the computer over Wi-Fi.** This was so for the title, the series, the 简/繁 switch, the read mark and the import options of books that are on both. They are sent now, and changes you made earlier follow with the next sync.
- **Sync on the computer said *Pairing code expired* although the phone was syncing.** The Sync page shows a code for pairing another phone, which runs out after three minutes. If a paired phone was syncing at that moment, its sync was shown as stopped, and its progress disappeared until it was done. The sync itself was never interrupted. Now the code just runs out, and the sync stays on the page.
- **Notes synced from the phone did not show on the computer until a restart.** This happened with the first notes of a book. They now appear in the book and under *Vocabulary → Notes & passages* as soon as the sync is done, also when a Dropbox sync stops halfway.
- **Boox: the screen flashed black when you tapped a word.** Opening the dictionary switched the Boox to its fast refresh mode, which clears the whole screen. The dictionary now keeps the refresh mode you read with. The setting *In menus and lookup* is now *In menus*.
- **E-reader edition: *Script* in the reader's settings was split over two pages.** It stays together now. The names of other settings no longer stand alone at the foot of a page either, such as the display contrast and light of a Boox.
- **Settings → Anki → Decks & fields on the computer: scrolling a list also scrolled the page.** The wheel now moves only the list of decks or note types, until its end is reached. It no longer pushes the fields of a note type sideways; hold Shift for that.
- **Reader on the computer: *Mature* under *Word highlighting → Anki status* did nothing.** With it on, words of mature cards are marked again, in comics too.
- **Comics on the computer: *Unknown* could leave words unmarked.** The statuses chosen for *Anki status* also counted there, so with *Not in Anki* off, most unknown words had no mark.

## [2026.12.29.00] - 2026-12-29

### Changed

- **Syncing takes seconds instead of minutes.** Every sync over Wi-Fi sent the whole progress history in both directions, and each device got its own entries back. Now each device says what it already has and gets only what is new, and nothing goes back to where it came from. The first sync after the update still sends everything once, and so does every sync as long as one of the two devices has an older version.
- **The first sync is faster too.** Saving the history takes about a third of the time on the computer, several parts are on their way at once, and with Dropbox a new device fetches the history files eight at a time.
- **Sync shows how far it is.** *Syncing progress history (202 pages)* is now *Sending progress history: 3,072 of 20,000 entries*, with a bar that fills.

### Fixed

- **Android recorded that all known words were gone and then back**, up to twice at each start, because the lists were compared before they were loaded. That made the progress history many times larger than it should be, and syncs slower with every start. It no longer happens. No word was lost: the lists themselves were right.
- **A one-time clean-up removes these false entries** on the computer and the phone. It runs in the background after the update and can take a few minutes. A sync shows it as *Cleaning up progress history, only this once*; if it takes longer, everything else is synced and the history follows with the next sync. Your words, reading times, lookups and goals stay as they are.
- **Android: a word file that can't be read is kept.** The next change replaced it with a nearly empty one before. Now it is set aside first, and new versions are written completely before they take the place of the old one.

## [2026.12.28.01] - 2026-12-28

### Added

- **Seasonal effects through the year** on desktop and Android. Besides December's snow, Home and the mascot now dress up for the Spring Festival (red lanterns, firecracker paper, sky lanterns on the last night), spring blossom, summer (fireflies in dark themes, dandelion seeds in light ones), the Mid-Autumn Festival (a moon that fills day by day, with the jade rabbit on the festival itself), autumn (maple and ginkgo leaves), Halloween (pumpkins, bats, a spider, a shy ghost) and New Year's Eve (fireworks). *Settings → Appearance → Seasonal effects* turns all of them off; with *Reduced motion* they stand still. The E-Ink edition stays plain.
- **A seasonal greeting beside the date on Home**, such as *Happy Halloween!* or *Mid-Autumn Festival is tomorrow*.

### Changed

- **Text sizes from 8 to 96 in the reader, on every platform.** Android stopped at 16 and 35, the desktop at 12 and 40, and a size synced from the other could be cut. Devices with an older version get the nearest size they know (12–48).
- **E-reader edition: pages instead of scrolling, everywhere.** Settings, lists, the dictionary, Contents, Library, Home, Vocabulary, Progress, Review and the setup now show one page at a time with a bar at the bottom: *Previous*, *2 of 6*, *Next*. No row is cut in half. Tap the number to see all pages and jump to one.
  - **Settings in tabs.** *Settings*, *E-Ink display & controls* and *Reading appearance* are sorted into tabs, and *Next* goes on into the next tab.
  - **The page buttons of the device work in menus too.** Turn it off with *Buttons also work in menus* under *E-Ink display & controls → Page turns*.
  - **Nothing to drag.** Sliders are now − and + buttons, and the choices of a menu are all visible.
  - **Panels in the reader stay at the bottom** with a close button and leave the page visible above. Reading tools are tiles that fit on one screen.
  - *Pages instead of scrolling* turns the pages off.
  - **Visual Novel has a plain white or black backdrop** there, as grey shows as dots on e-ink.

### Fixed

- **Android: switching full screen on or off moved the book back**, up to several pages after a few taps. The reader now stays at the exact place whenever the page is laid out anew, also after a change of text size or margins.
- **Desktop: resizing the window or changing the text size moved the book** to other words, as the page number stayed and not the place. Now the page with the same words is shown, in vertical text too.
- **Android: Settings and the book page forgot their place** when you came back from one of their pages.
- **E-reader edition: the first press of a page button after touching the screen did nothing.**
- **Sync over Wi-Fi stopped with "invalid type: floating point … expected u64"** once both devices had flashcards in Review. Nothing was lost, but nothing was synced either. Updating either the computer or the phone is enough to cure it.
- **One damaged entry no longer stops a whole sync**, over Wi-Fi or Dropbox, on the computer and Android. A book, reading session, setting, flashcard or page of the reading history that can't be read is left out and named in the sync's result, and everything else is synced. If flashcards or the reading history fail, books, settings and files still go through.
- **Desktop: seasonal effects froze while Settings or another dialog was open** and jumped ahead when the mouse moved over it.
- **Desktop: square corners on rounded cards.** The light edge and tint of cards, book covers and pictures, table headings, and the side lists and footers of dialogs now follow the round corners.

## [2026.12.28.00] - 2026-12-28

### Changed

- **Faster Progress history sync on desktop.** LAN and Dropbox Progress history exchanges now reuse a single SQLite session with WAL `synchronous=NORMAL` instead of reopening, re-configuring, and checkpointing `progress.sqlite` on every 256-row chunk.
- **Clearer sync progress and diagnostics on desktop and Android.** Both apps now show what is happening during preparation (*Waiting for the phone/computer…*, *Syncing progress history (N pages)…*, *Syncing review cards…*), surface elapsed stall time on desktop if nothing moves, note that *What to sync* edits apply to the next sync while one is running, and include live sync activity, connection errors, and post-pairing failures in *Copy sync report*.
- **Faster, lighter Android and E-Ink builds.** Added a size-optimized, stripped Android native release profile with tighter R8 shrinking and updated baseline profiles; shared process-wide Jieba, LTP, and Hanconv instances; moved dictionary reloads and Boox probes off locks/main thread; rendered Anki structured HTML on demand; batched horizontal vocabulary underlines and cached page RenderNodes, ruby layouts, and Review writing-pad paths; and tuned Android SQLite WAL settings for Progress and Review.
- Your Library's books are analysed again once after this update.

### Fixed

- **Sync: reading on Android during automatic sync could trigger false reading-position conflicts.** Sync acknowledgements now update active in-reader positions (`livePlaces`) and keep acknowledged revisions in ancestor history if you turn pages while a sync is in flight.
- **Onyx Boox (E-Ink edition): hardware EPD refresh, Regal repaint, contrast, and frontlight controls on Android 11+.** Initialized `HiddenApiBypass` before Boox SDK setup so native EPD hooks resolve on modern firmware, verified contrast changes with an EinkWise notice when managed by the system, and removed unsupported EAC override toggles.

## [2026.12.27.01] - 2026-12-27

### Added

- **E-Ink: customizable top and bottom full-screen status bars.** Enable either or both bars under *Settings → E-Ink display & controls → Customize status bars & items*, with a pinned live page preview, quick layout presets (*Kindle (Bottom)*, *Split (Top & Bottom)*, *Minimal*), optional top/bottom progress line, and per-item placement across left, center, and right for page/location, book progress %, chapter title, time left in chapter, % left in chapter, time left in book, battery, and current time (all using Reed icons).
- **E-Ink: always open reader in full screen** option (off by default). On E-Ink builds, tapping a status bar enters or exits full screen so accidental page taps never toggle toolbars.
- **E-Ink: 0–30 Bold enhancement** for smooth glyph stroke thickening on both horizontal and vertical text and pronunciation guides, available in *E-Ink display & controls* and live inside the in-reader *Reading appearance* (`T`) sheet.
- **E-Ink: separate *Tap to turn pages* and *Swipe to turn pages* toggles**, plus in-reader *E-Ink settings* access from Reading tools and Reading appearance, and a *Keep screen awake while reading* toggle.
- **Onyx Boox hardware integration** on the E-Ink edition: native EPD refresh modes (*System default*, *Normal*, *Regal*, *Balanced*, *A2*, *X-Mode*), automatic fast refresh for menus, sheets, and the popup dictionary with clean *Regal* repaint when returning to reading, *Deep full refresh (`DEEP_GC`)*, hardware dithering, global display contrast & high-contrast toggle, dual Cold/Warm (or single) frontlight sliders, and Boox App Optimization (E-Ink Center) overrides.
- **Progress: richer *One character* view with bundled character reference data** on desktop and Android. Shows readings, concise learner meanings, radical (with meaning), stroke count, component decomposition, origin/etymology hints, Traditional/Simplified counterparts, and Japanese grade / old JLPT / newspaper frequency from compact bundled KANJIDIC2, CC-CEDICT, and Make Me a Hanzi tables (no external dictionary required), with tap/click on the character to copy it to the clipboard.

### Changed

- **Progress: redesigned *One character* layout** on desktop and Android. Replaced the confusing raw rows below the card with a structured board featuring a clear *Your status* card (separating recorded reading/study from Library book occurrences, with *Mark known* / *Mark unknown* / *Undo* actions) and a clean *Words with …* list that explains hidden proper-name occurrences in the subtitle.
- **E-Ink: larger typography scale and high-contrast controls**, with interface scaling extended up to **200%**, larger touch targets, and solid black-on-white selected chips.
- **Reed icons:** replaced remaining Unicode/emoji icons across desktop and Android with unified Reed icons, including battery status, `bold-text`, `brightness`, `warmth`, sorting arrows, `pin`, `series`, `sleep-timer`, `ui-scale`, `visual-novel`, and E-Ink reader chrome.

### Fixed

- **E-Ink: tapping words near page edges turned the page instead of looking up the word.** *Only turn pages on empty space* now checks word hit-testing across the entire page before triggering tap-zone turns.
- **Android: bottom sheets and dropdown menus ignored the custom *Interface scale*** (for example at 130%+ scaling) because separate Android overlay windows reset density. Sheets, drag handles, and dropdown menus now preserve the chosen interface scale consistently.

## [2026.12.27.00] - 2026-12-27

### Added

- **Review: optional *Study learning cards early* (learn-ahead limit)** on desktop and Android. Off by default under *Settings → Review → Memory*, with an adjustable 5–60 minute window (20 minutes when enabled) and an always-visible warning explaining that pulling learning cards early deviates from standard FSRS-7.
- **Review: customizable per-part card fonts and sizes** on desktop and Android. Independently configure Word, Reading, Meaning, Sentence, Dictionary, and Notes typography per device, with per-language defaults, copy-sizes-to-all-languages, and per-deck overrides (accessible from Study's `Aa` / `…` menu, Settings, and Deck options).
- **Searchable *Icons & buttons* help** on desktop and Android to find controls, shortcuts, and buttons across the app and see what each does.

### Changed

- **Desktop Settings and Card fonts & sizes modals** can now be moved by dragging their header and resized from any edge.
- **Review: Anki day rollover** is now imported automatically, and changing *A new day starts at* re-buckets existing reviews to match.

### Fixed

- **Progress: Hanzi/Kanji tile grid** stays anchored at the start when selecting a character past row 4 instead of shifting earlier rows out of reach.
- **Progress fixes across core, desktop, and Android:** improved Word lists and Word history evidence/status controls, retention pruning and sync/backup consistency, Japanese and Traditional Chinese character folding, goal/forecast/recap calculations, and Read Aloud and comic lookup wiring.

## [2026.12.26.01] - 2026-12-26

### Changed

- **Faster, lighter Progress on computer and Android.** Progress now keeps composite SQLite indexes and local daily vocabulary and review summaries so Overview, Calendar, Explore, and Goals load without replaying full histories into memory, and Android releases Progress caches and cover bitmaps when leaving the tab or under memory pressure.

### Fixed

- **Android: Korean particles and inner syllables could not be tapped for lookup** (for example `으로` in `계곡으로`). Tapping Hangul in books, comics, and dictionary popups now starts the lookup at the exact tapped syllable—matching the computer and Chinese/Japanese—while long-pressing still selects the whole eojeol.
- **Review: FSRS rating intervals no longer jitter** by a millisecond when computing next-review choices.

## [2026.12.26.00] - 2026-12-26

### Added

- **Review: flashcards inside 夜读** (Experimental, off by default), on the computer, Android and E-Ink. Turn it on under *Settings → Review* or in the setup wizard. If you update from an earlier version, 夜读 asks you once.
  - Cards come back just before you would forget them (official FSRS-7), with a daily plan, a streak, undo, typed answers, in-study card text size, and optional *Move dates by a few days* fuzz.
  - Bring decks from Anki with their dates, pictures, sounds, math formulas, and image occlusion, or a word list as `.csv` or `.tsv`. Cards are drawn in your theme, not in the deck's own styling. Send decks or selected cards back as `.apkg` or `.colpkg`.
  - Make cards for words, writing practice, front and back, clozes, and pictures with covered parts, or with **+** in the popup, Notes & passages, Vocabulary, and Book analysis (choose one or more card types and a target deck per language, or convert existing cards between types without losing history).
  - Standalone **Writing cards** show a clozed sentence, reading, meaning, and a one-character-at-a-time stroke-order pad with bundled Chinese (Make Me a Hanzi) and Japanese (KanjiVG) stroke data, optional *Snap strokes to guide*, and an on-demand writing pad on any card.
  - Browse, search, filter, and batch-edit cards; check Review statistics (activity heatmap, forecast, retention, Chinese/Japanese character grid, and prediction fit); study custom subsets with *Choose cards*; spread a backlog with *Welcome back*; and spot leeches.
  - Connected to your books: Review cards count toward known-word coverage and Progress without double-counting Anki, *Prepare chapter* pre-teaches new words (including at chapter's end), *By book* prioritizes upcoming chapters, mature cards can show *Fresh sentences* from your books, and *Open in the book* peeks at a card's original sentence without losing your place.
  - Sync cards, reviews, decks, settings, and optional media over Wi-Fi and Dropbox; include them in `.yedubak` backups; and inspect, restore local 7-day automatic backups, or clean up unused media under *Settings → Storage*.
  - Game controller support with custom button mapping, optional finish-screen mascot lines, quiet medals, and confetti (never on E-Ink or reduced motion), plus an optional exact-minute daily reminder on Android.
  - Choose any number of new cards a day. Repeats have no limit unless you set one.
- **Optional break reminders**, on the computer, Android, and E-Ink. Turn them on under *Settings → Reading* (or *Settings → Reading goal & speed* on Android) for **Rest your eyes** (default 20 min), **Check your posture** (30 min), and **Drink water** (60 min), each configurable from 5 to 120 minutes.
  - Reminders count only active reading time across books, comics, live web pages, and Bilibili Manga (and background Read aloud for posture and water), reset after 5 minutes away, keep at least 3 minutes of reading between prompts, and wait until popups, menus, selections, and celebrations are out of the way.
  - Choose between three cat icon sets (**Ginger**, **Tuxedo**, and **Calico**) with crisp downsampled icons and a dark-surface rim.
  - With the reading companion on, the companion pops out with the icon and a spoken reminder in all seven languages (14 voices, matching each existing mascot voice), pausing Read aloud and Visual Novel auto-advance while speaking and staying silent when Android's ringer is off or during a call. With the companion off or on E-Ink, a quiet banner appears instead.
  - Reminder intervals, spoken toggle, and chosen cat icon sync between devices with *Goals and timer*.
- **Korean grammar and conjugation breakdown** in the dictionary popup, shared on desktop and Android: inspect inflected verb and adjective steps with plain-English explanations, categories, and NIKL curriculum levels.

### Changed

- **Reed interface icons**: unified custom interface icon set across desktop and Android.
- The known-word shares of your books are worked out again once after this update.

### Fixed

- **Android: cards for AnkiDroid had stray 【】 lines** in the plain-text meaning of words from CC-CEDICT and similar dictionaries. It is now the same text as on the computer.
- **Android: large *Interface scale*.** The setting itself was squeezed into single letters at 150 %, and its *+* moved away under the finger. Long tab names such as *Vocabulary* are no longer cut off.
- **Linux: websites were broken on desktops without a settings portal.**

## [2026.12.25.00] - 2026-12-25

### Added

- **All your notes in one place.** *Vocabulary* has a new page with the saved passages and notes of every book in a language: *Notes & passages* on the computer, *Notes* on Android. Search them, show only those with a note, edit a note, or open one in its book. Your reading place stays where it was; *Back to place* takes you there.
- **Linux and macOS: websites and Bilibili Manga inside the Comics tab** (Experimental). Pages are live in 夜读's own window, as on Windows: scroll on while words are marked and looked up. The *Bilibili* section is there, too. The separate window with *Look up this page* is gone.
- **Words your dictionaries don't have can stay out of the popup.** When the book's word is in none of your dictionaries, its own entry stands above the others. Turn off *Show words your dictionaries don't have* in the popup dictionary's settings, and the entries your dictionaries do have come first. The word then only shows if nothing else is found.
- **A start date without marking a book read**, on the computer and Android. For books you began in another app and have not finished, or dropped: choose *Mark as read or started…*, enter the date and press *Save start date*. The book stays unread. The date shows in the reading statistics and is filled in when you later mark the book read. It syncs with *Past goals*, and *Unmark read* now keeps it, too.
- **Tracking sets the start date.** When reading time starts to run in a book you have not read in 夜读 before, on its own or with **P**, that day becomes its start date. A date that is already there stays.
- **Android: *Recent unexpected exits*** in the settings, next to the crash log. It also lists the times Android ended 夜读, for example when memory ran out, which leave no crash log.

### Changed

- **Progress pages open at once**, on the computer and Android. Their figures load behind them.
- **Android: the reading path gives titles the full width**, with a small cover beside them. The figures of a book are behind an info button, and *Read*, *Mark read*, the arrows and ✕ have a row of their own.

### Fixed

- **Progress needed very much memory with many books**, which probably closed 夜读 on some phones when a page was opened. The word lists of the books now stay on disk: 15 MB instead of 406 MB in a test with 100 long novels.
- **Progress: *Filters* opens a list of choices** instead of jumping down to *All figures and settings*. The list holds what changes the page you are on, such as author, reading mode or deck, and *Clear filters* when one is set. Pages with nothing to filter no longer have the button, and neither has *My goals*, where it only opened the list next to it.
- **Nested dictionary popups stayed open on the computer when the pointer went back to the popup below.** With auto-hide on, they now close, unless the pointer is on the word they belong to.
- **Android: cards no longer fail when the phone has stopped AnkiDroid in the background.** Some phones end AnkiDroid while you read and don't let it start again.
  - While a book or comic is open, 夜读 keeps AnkiDroid in use, so that Android is less likely to end it.
  - If AnkiDroid still doesn't answer, new cards wait in 夜读 with their audio and picture. Tap *Open AnkiDroid* and come back, and they are added. *Settings → Anki* lists them.
  - *Settings → Anki* now says when AnkiDroid isn't answering, instead of *Connected*.
- **Android: saved passages and notes got lost when a book was replaced by a new edition**, such as a JJWXC novel with more chapters. They now move to the new edition.
- **Crash soon after the start on the computer**, new in 2026.12.24.00. It happened when a shortened title or other line with characters such as ’ or é got more room.
- **The dictionary popup on the computer jumped back to the top** when you opened or closed a dictionary or a fold in a definition, or clicked *Show more*. It now stays where you were.
- **The dictionary popup did not always follow the theme of the pages** on the computer. With *Same as pages* it now also follows a theme saved for one book and *Follow app theme*. So does the mascot in the Reader. A custom theme whose *Page* colour was changed but not its *Bar / Popover* colour now gives the popup the page colour, not that of the theme it was copied from.
- **A custom theme chosen for the popup got lost in sync** between computer and phone, and so did a change back to the theme of the pages. Android's settings showed a custom popup theme as *Match reader*.

## [2026.12.24.00] - 2026-12-24

### Added

- **Bilibili Manga in 夜读's own design** (part of Comics, Experimental; Windows and Android). The Comics tab has a new *Bilibili* section.
  - Recommendations, rankings, updates by day, categories, search and your shelf on Bilibili. Each comic has its own page with a chapter list you can search and sort. Words in titles and descriptions can be looked up.
  - Chapters open in 夜读's reader with its bars, keys and page slider, as strips, single pages or spreads. Words in the pictures are marked and looked up as in your own comics.
  - Tap or click a panel to zoom in on it, and again to go back. On the phone you can also pinch, and a double tap always returns to the whole page.
  - Lists and comic pages from your last visit show at once, also after a restart, while 夜读 asks Bilibili for the current ones. If Bilibili does not answer, you keep the last ones.
  - 夜读 remembers where you were in each chapter, marks the ones you have read and offers the next one at the end. *Continue* brings you back to the same place. Right-click a chapter, or press and hold on the phone, to mark it as read or unread.
  - You can sign in on Bilibili's own form. 夜读 never sees your password, and the sign-in stays on the device.
  - Locked chapters and chapters that are not offered in your region stay that way; 夜读 says why. If Bilibili changes its pages, the original page is one click away.
- **Read comics on websites and look up words in them** (part of Comics, Experimental). The Comics tab has a new *Web* section with an address bar, bookmarks and the sites you visited.
  - 夜读 reads the text in the pictures on your device, also where a site draws its pages itself, and marks the words you don't know. The page's own text can be looked up, too.
  - On the computer hover or click as in the Reader. On the phone tap a word; on links and small pictures press and hold.
  - Text that was read once stays: scrolling back shows it at once. The next pictures of a page are loaded ahead, for sites that are slow.
  - On phones, chapters on Bilibili Manga open in the full width of the screen and without the site's buttons.
  - The language is found from the text. If you choose another one, 夜读 remembers it for that site.
  - Downloads, links to other apps, camera, microphone, location and notifications are refused. Sign-in pages are never read. *Clear web data* removes cookies, visits and recognised text of one site or all.
  - On Linux and macOS a site opens in a window of its own. *Look up this page* sends a picture of it to the comic reader.

- **More around Comics** (Experimental):
  - **Anki cards show the panel.** The card's *Picture* field gets the panel around the word, from your own comics, websites and Bilibili. The sentence and the comic's title go on the card as well, and on the computer comic cards now have spoken audio.
  - **Reading time.** Comics count towards your goals, streaks, days and sessions, with the characters of the text on the page. The time runs only while you read and can be paused in the reader's menu. Reading speed is still measured on books alone. Until you update them, your other devices show comics as removed books and count them in their speed.
  - **Sync.** Where you stopped, bookmarks, corrected text and how each comic is shown go to your other devices, over Wi-Fi and Dropbox. Files, pictures and sign-ins do not. Comics you have only on another device are listed under *On your other devices*; add the file and it opens where you stopped. New choice: *Comics*.
  - **Home.** Comics you are reading stand among the recently read books. Each says whether it is a file or from Bilibili.
- **A model of its own for Japanese comics** (Experimental). Japanese is now read by PP-OCRv6 Manga, made by Kellenok and trained with the Manga109-s data set. It misreads fewer words, above all small kana, long marks, white text on black and text over drawings, and is a little faster. It is one more download of 23 MB; 夜读 asks for it when you open a Japanese comic. Japanese pages you have already read are read once more; your corrections stay.

### Changed

- **The dictionary popup's buttons on the computer look like the phone's**: plain icons without frames for known, name, saved, word history and Anki. The corner for resizing width and height together has a clearer mark.
- **Comics on the phone: only swipes turn pages.** A tap at the side no longer does, so a tap that misses a word or a panel leaves you where you are. The E-Ink tap zones still turn pages when you switch them on.

### Fixed

- **Read aloud and card audio when Azure cannot be reached:** the computer uses its own voice.
- **The Anki card window opened behind the dictionary popup** on the computer.
- **A backup with nothing but Bilibili history** left that history out.

## [2026.12.23.00] - 2026-12-23

### Added

- **Comics (Experimental)**, off until you turn it on in Settings → Comics. It adds a Comics tab on desktop and Android.
  - **Your own files.** Add CBZ, CBR, CB7 and CBT files, comic EPUBs and folders of pictures. Volumes of a series are grouped, and Continue reading brings you back to your page. 夜读 reads the files where they are, or keeps a copy if you choose.
  - **Dictionary lookup in the picture.** 夜读 reads the text on the page on your device, in Chinese, Japanese and Korean, and opens the same dictionary popup as the Reader. Text files from Mokuro are used when a comic has one.
  - **A reader for comics.** Single pages, double pages or one long strip, in either direction. Click or tap a panel to zoom in on it.
- **A new Sync window and new sync screens**, with the same names on the computer and the phone.
  - **You see what happens.** The step, the file, how much is done, the time left and a Cancel button. Each phone, each computer and Dropbox keep their last result: when, what was synced, and what was left out with the reason. "Copy sync report" copies this for a bug report, without the titles of your books.
  - **19 choices with an explanation** take the place of about 40 switches. The finer ones are under "More choices".
  - **One set of choices per computer and phone.** Change them on either one. If the two differed before, the screen says so once and offers to turn on what was off.
  - **A mark on Sync** if automatic syncs fail three times in a row, or if you have to do something. Long syncs on the phone show a notification.
- **Select and copy any text in the dictionary popup**, on the computer and the phone: the word, its reading, definitions, examples, tags and dictionary names, also across several entries. On the phone press and hold. On the computer drag, double-click a word or triple-click a line, then press Ctrl+C or right-click. Ctrl+A selects everything.
- **Choose the size of the dictionary popup on the phone.** Drag the mark at its edge. The size is kept; double-tap the mark to go back to the default.

### Changed

- **A more compact dictionary popup on the phone.** It takes up at most a third of the screen, unless you make it larger. The buttons are closer together, word history is one of them, and levels, rank and counts share one line.
- **The reading stands above the word** in the dictionary popup, on the computer and the phone. Pinyin is written as one word (zhōngwénxué, xī'ān) and centred.
- **Update the phone first.** An older 夜读 on the phone can still delete a dictionary that you deleted and added again.
- **Deleting a dictionary, font, reader background or goal sound asks** whether to delete it on this device or on all devices, if it is synced.
- **Dictionaries are synced over Wi-Fi by default** when you pair a phone. Pairs that you have keep their setting. For Dropbox they stay off, and 夜读 asks first if they need more than half of your free space there.
- **The keys of paired phones are encrypted** on the computer, with a key from Windows Credential Manager, the Keychain or your keyring. You don't have to pair again. If you go back to an older version, you do.

### Fixed

- **Read aloud turns the page within a sentence, on the computer and the phone.** When a sentence goes on to the next page, the page turns as the voice gets there, not after the sentence is finished. The computer also stayed on the first page of a long paragraph until all of it was read, and took you back there if you turned the page yourself. The moment is estimated from how far the voice is through the sentence, so it can be slightly early or late.
- **Dictionaries that never arrived over Wi-Fi.** Above 120 MB or 24 files they were left out without a word. Now they all go, also in several GB, and a sync that breaks off continues where it stopped.
- **First syncs that never ended.** The pairing code ran out during a long sync, the phone gave up while the computer was still preparing the list, and one damaged book stopped everything. More than 500 books, 5,000 reading sessions or 16 MB of lists failed too.
- **Dictionaries that disappeared or could not be added again.** One deleted on one device was deleted everywhere, also where dictionaries were not synced, and came back only for a moment when you added it again. A newer edition now replaces the old one and keeps its place in the order.
- **Wi-Fi and Dropbox used together.** They now wait for each other. A position conflict that both report is shown once, and your choice settles it for both. Before, a computer could report conflicts that were none. A device that still runs an older version can cause that question until it is updated.
- **Dropbox on slow connections.** Large files go in parts and continue. One file or folder that fails no longer stops the rest, and disconnecting ends a running sync.
- **Settings that went back to an older value** when neither device knew when they had changed, or when you changed them during a sync. If a device's clock is wrong, 夜读 says so.
- **Switches on Android that are off** no longer look disabled: the knob and outline are clearly visible.
- **Resizing the dictionary popup on desktop.** Dragging an edge did nothing when making the popup smaller and jumped when making it larger. All four edges and the corner now follow the pointer, the popup stays where it is, and the size is kept.

## [2026.12.22.01] - 2026-12-22

### Fixed

- **Pairing over LAN stopped with “The peer requested settings outside the offer.”** The phone also asked for settings the desktop had nothing saved for, such as an empty saved-words list or reading plan, and the desktop closed the connection. The phone now asks only for what is there, and the desktop ignores such requests, so updating either one is enough.
- **“AnkiDroid notes unavailable” when syncing card statuses.** Since 2026.12.22.00 the sync stopped if you had no cards of one status, such as none in Learning, and your decks were not sorted by language if one of them had no notes of its own. Both work again.

## [2026.12.22.00] - 2026-12-22

### Added

- **Progress**, a new section on desktop and Android with the same pages on both. It replaces Stats in the Android navigation and keeps everything Stats showed.
  - **Goals.** Follow dated goals for reading, vocabulary, characters, books, series, coverage, levels, pace and more. They can have schedules, rest days, milestones and several conditions, show what is needed each day, and one can be pinned to Home.
  - **Vocabulary.** See how your vocabulary grew by source, why each word was gained or lost, the history of a single word, how well new words stay, known characters, level lists and frequency lists.
  - **Library.** Coverage of your books over time, books that became readable, and a word list that prepares a chosen novel.
  - **Reading.** Pace, dictionary use, words you keep looking up, words learned while reading, comfortable difficulty and comparisons of rereads.
  - **Anki.** Import your review history on request to rebuild earlier vocabulary, see forecasts with their uncertainty, plan new cards and compare review time with reading time. Your collection and its schedule are never changed.
  - **Journal.** Calendar, day view, timeline, personal records, monthly and yearly recaps with a picture to share, and optional achievements.
  - **A layout made for both screens.** Every page shows one main figure, a chart or list and what to do next. Desktop and tablets have the sections in a side bar and use the room of a maximized window; phones have Overview, Goals, Calendar and Explore, with a search for reports. The exact figures and older controls stay under “All figures and settings”.
  - **Achievement emblems.** Choose between three sets, Moon Gates, Star Atlas and Night Library, in Settings → Appearance.
- **Progress history.** The app now records vocabulary changes, lookups, saved words and new cards on your device. Detailed reading history, off unless you turn it on, also keeps which words you met and where. No passage text is saved. You can pause, export or delete the history, and syncing it is a separate choice.
- **More in the study list TSV.** Book → Export → “Study list TSV…” on desktop and “Unknown study list (.tsv)” in Book Analysis on Android now also give, for each word, how often it appears in your whole Library, its number in every frequency dictionary you have enabled, their harmonic mean, and the full paragraph the book first uses it in. The study lists of Reading Path have the same columns, and so do those of `hanstat-cli --plan --study-lists`, now `.tsv` files. Both platforms write the same file; new columns come after `word`, `count` and `level`.
- **Backups include the Progress history** (`.yedubak` version 2). Older backups still restore. An older 夜读 cannot open the new ones and asks for an update.

### Changed

- **Every form of a known word counts as known.** Mark 뽀뽀하다, 食べる, *gehen* or *go* as known and 뽀뽀했다, 食べていた, *ging* and *went* are no longer underlined, in every language, on desktop and Android. To mark each form on its own, turn off “Count every form of a known word as known” (desktop: Settings → Reader and Vocabulary; Android: Settings → Analysis options). The choice syncs with your reading speeds. Library counts always go by dictionary forms.
- **Anki decks per language.** The decks and note types that count as known words are now chosen for each language, on desktop and Android. Your current choice is sorted into languages once, by what the cards hold; check it in Settings → Anki. A language with nothing chosen counts no Anki cards.
- **One-time Library re-analysis.** Text analysis and coverage were updated for Progress, so your Library is analysed again in the background after the update.

### Fixed

- **Korean words still underlined after marking them known.** The popup marked the form in the text (뽀뽀했다) while the reader looks for the dictionary form (뽀뽀하다). Desktop and Android now mark the same word in every language, and the forms you marked before count for their dictionary form too. A Korean word with a particle opens on the word itself (말이 on 말).
- **Wrong dictionary forms in French, Spanish, English and German.** *regardait* became “regardare”, *Straßen* and *neuen* stayed as they were, so marking *regarder*, *Straße* or *neu* known changed nothing. Each form now leads to a real word.
- **Words marked while a book was being analysed** could turn unknown again on desktop when the analysis finished.
- **The app froze** when looking up some German words, such as *essen*.
- **JJWXC sign-in never opened a window on Mac.** Both “Sign in” and “Open WebView login” waited for a page that never reported back, so signing in and VIP chapters could not work there. The window now opens in front, notices when you are signed in, shows captchas and accepts ⌘V. Free chapters, Windows, Linux and Android were not affected.
- **Search in the desktop reader hid the word it found.** On narrower windows the panel could cover the match. It now moves to the other side of the page, or becomes a one-line bar if the word would be under it on both sides. In scrolling mode, a match deep in a long paragraph is scrolled into view.
- **Overlapping buttons in the desktop reader's top bar** on narrow windows, or with large interface text.
- **The `count` column of Reading Path study lists** held the word's place in the list on desktop. It is now how often the book uses the word.
- **A crash on very long words** in English, German, French and Spanish books. A drawn-out cry or a pasted link of more than 45 letters stopped the book's analysis, and could stop the reader.
- **No word audio on AnkiDroid cards.** Since 2026.12.19.01, `{audio}` stayed empty on every new card. It has the word's audio again. If audio is ever missing, the message after adding a card now says so. A word also never gets another word's clip, and Azure is used again once it can be reached.
- **Boxes around every paragraph and heading** in the e-reader version. Many books set a page background, often just “transparent”, and it was drawn as a frame around each paragraph. Page backgrounds are now left to the reader's own page on Android and desktop, where they could also show as pale or dark blocks behind the text. Boxes the book really has, such as notes and coloured headings, stay.
- **Known words from another language’s Anki cards.** Chinese cards also counted as known Japanese words (印度 as インド), Japanese ones as Chinese, and English, German, French and Spanish cards for one another. Totals and coverage can go down in languages that were counted this way.
- **Replacing your profile from a backup** kept the old daily goals, lookups, finished dates and hidden books and mixed them with the restored ones.
- **Replacing your profile from a backup with dictionaries** failed on Windows with “Access is denied”.
- **Finished dates set on Android** never reached your other devices.
- **A synced or restored daily goal** no longer adds a second entry for today.
- **A damaged history file** no longer blocks Progress. It is kept next to a new one, and the app says so.

## [2026.12.19.01] - 2026-12-19

### Added

- **Cross-Platform Sync v4 & Asset Parity (Dropbox & LAN).**
  - Portable Read Aloud preferences (`sync_tts_prefs`, default ON — speed, per-language voices, pause between sentences, follow page, sentence repeat, skip headings/Ruby, and local speech settings; never syncs API keys/secrets or active engine), Reader Appearance (`sync_appearance`, opt-in default OFF), and AI Writing Style scores (`style_ratings`) now sync across Desktop and Android over both Dropbox and LAN.
  - Added Dropbox dictionary folder auto-migration (`/assets/dictionaries` → `/assets/dicts`), custom-column deletion tombstones (`deleted_custom_columns`), per-book `reading_position_history`, `book_audio` sync for cached audio clips, Android LAN peer rename/remove and per-category sync toggles, and desktop/Android sync status & diagnostic banners.
- **Reader, Typography, Modes & Visual Novel Parity.**
  - **Desktop:** Added Visual Novel mode (`V` toggle, background picker/import, opacity/dimmer, blur, dialogue-box height/opacity, speaker extraction, portrait framing), inline footnote popups, Reading Ruler / focus mask (`R` toggle, configurable band height & dim opacity), Bionic / bold-prefix reading mode, Auto-Scroll mode with adjustable WPM & pause-on-interact, chapter progress bar + jump slider, in-chapter Find bar (`Ctrl+F` / `Cmd+F`, regex & case sensitivity, match navigation), custom theme editor & import/export, tap-to-turn zones, full Quote Card image exporter (custom aspect ratio, fonts, themes, cover art & metadata), and CJK/European punctuation/indentation typography parity.
  - **Android:** Added Reader Find-in-chapter & cross-book search, full Quote Card image export parity, Reader shortcut & hardware key bindings (including volume-key page turns & e-ink gestures), Reader appearance theme editor & per-book display overrides, Visual Novel mode enhancements, and continuous-scroll / spread / vertical text layout parity.
- **Dictionaries, Popup, Vocabulary & Anki Parity.**
  - **Desktop:** Added pitch-accent contour graphs & downstep markers, frequency rank badges, inline dictionary reordering & per-dictionary enable/disable toggles, popup display & Anki field template customization, multi-word / compound lookup & inflection stripping for Japanese, Korean, Chinese, and European languages, Saved Words bookmarking (`S`) with custom notes/definitions, and rich AnkiConnect card creation with audio, sentence furigana/pinyin, and custom tags.
  - **Android:** Added pitch-accent graphs & frequency rank badges in the Reader lookup sheet, Yomitan dictionary priority reordering & enable/disable toggles, AnkiDroid custom field-mapping templates & duplicate checks, popup customization settings, and shared language-aware morphological lookup parity.
- **Read Aloud, Native OS System TTS, Media Controls & Sleep Timer.**
  - **Desktop:** Added native offline **System TTS** (`Windows` WinRT OneCore/SAPI, `macOS` `AVSpeechSynthesisVoice` / `say`, `Linux` `espeak-ng`), OS hardware media-key & lock-screen integration (`Windows` SMTC, `macOS` Now Playing, `Linux` MPRIS), Sleep Timer (minutes or end-of-chapter with gentle fade-out), sentence repeat & pause-between-sentences controls, and parallel batched local Qwen3-TTS chapter audio pre-generation (`local_parallel`).
  - **Android:** Added Sleep Timer (minutes or end-of-chapter with fade-out), sentence repeat & inter-sentence pause, MP3 chapter audio decoding alongside Opus (`symphonia`), and synced Read Aloud preferences.
- **Home, Mascot, Library, Book Analysis, Reading Path, Stats & Book Report Parity.**
  - **Home & Mascot:** Unified cover tap targets across Desktop and Android to open the Reader directly (Book Overview remains in the card menu / long-press / Overview button). Added chapter title & relative last-read age, `Days` KPI, localized 7-language goal cheer text, 22-step mascot shuffle interval, exact-minute dusk/dawn picker, live Mascot preview card in Desktop Settings, and Android 50 Hz PCM RMS lip-sync, pixel-art weapon glints vs. flute notes, celebration sparks, 3 firefly flight modes, and separate reader/goal-cheer mascot toggles.
  - **Library:** Added Desktop `"All languages"` combined tab, `In progress` filter, custom-column filter drawer, Author & Series search, custom column rename/reorder/undo-delete, bulk `Reset stats`, auto-detect series on import + bulk `"Auto-detect series"`, and inline Series & Custom Fields editors on Book Overview. Added all 33 categorized built-in columns & sorting, wide-screen/tablet scrollable Table view, 5-band style-adjusted Difficulty filter, and bulk re-analysis controls on Android.
  - **Book Analysis & Reading Path:** Added Desktop Korean Grammar tab & summary card, `From reading` & `Notes` tabs, Korean Name Suggestions with bulk `"Tick best guesses"` & projected coverage lift, `BookAnalysisOptions` modal (`Language`, `Segmenter`, `TXT Encoding`), interactive Reading Speed Simulator, `U+XXXX` codepoints, `.epub` copy & unique-character exports, and Reading Path inline top-15 study words & `.tsv` export. Added Android JLPT / Jiten / KANJIDIC2 / CEFR / HSK 3.0 / NIKL level bars, Cumulative Coverage Curve, running-words Known Breakdown with `Listed`, synced AI Writing Style score, Sections `"Read"` jump, Master CSV / `.hbook` & Audiobook exports, and Reading Path inline Difficulty/Read/Mark-read actions.
  - **Stats, Tracker & Book Report PNG:** Added Desktop Collection inline `In progress` & `Books read` lists, 3-segment `Reading vs listening` card, Avg/Peak speed header, all-7-language manual speed overrides & 30-day summaries, and Custom Goal Sound import/preview/reset & TTS cheer synthesis. Added Android `All time` (yearly), `Year` (clickable monthly), and `Day` (Read vs Listen) bar charts, 52-week heatmap, `Finished` / `Streak` / `Goal streak` / dual speed KPIs, granular idle-timeout & day-start sliders, pre-reset SQLite backups, and upgraded Book Report PNG (`Personal`/`General` modes, 4 theme presets, live preview modal, coverage curve, and full level breakdowns).
- **Catalogues, Book Import, Android OS Intents, Settings, Wizard & Updates Parity.**
  - **Catalogues:** Added Desktop DuChinese multi-level filter, persisted filter/sort prefs, `"Update edition"`, and cancel; JJWXC persisted `include_notes`, 2FA resend countdown & alert mirroring; Slow Chinese search, offline archive cache, imported tracking, and CC BY-NC-ND links; Duru search, `"Hide imported"`, `"Select shown"`/`"Clear"`, MB size, and publisher link. Added Android guest browsing/downloading of free JJWXC chapters + `"Select free"`/`"Select VIP"`, DuChinese `"In Library (简/繁)"` opposite-script badge, and Duru re-estimation on already-imported editions.
  - **Android OS Intents & Desktop Duplicate Title Dialog:** Android now handles `"Open with"` (`ACTION_VIEW`) for `.epub`, `.txt`, and `.hbook` files and `"Share text"` (`ACTION_SEND`, `text/plain`) with a quick sheet to edit title & language and choose **`Save to Library & Read`** or **`Quick read`** (scratch session with in-reader `"Save to Library"`). Desktop single-file import detects duplicate titles and offers **Replace** (migrating place, stats, saved items, read mark, custom fields & emitting `rekeyed_books`), **Keep both**, or **Skip**.
  - **Settings, Setup Wizard & Updates:** Added Desktop per-category disk usage breakdown & `"Clear analysis cache"`, crash log persistence (`logs/last_crash.txt`) & viewer/copy/clear in System, Open-Source Licences & Acknowledgements in About, and Wizard `Follow app` / `25 min` goal / font glyph previews. Added Android `Reduced motion` toggle in Appearance, Wizard aggregate progress bar + per-item failure reasons, and byte-level APK download progress in Updates.
- **Saved Words Manager UI & Full Backup/Restore (`.yedubak`) across Desktop and Android.**
  - **Saved Words Manager:** Added a dedicated **`Saved words`** tab in Vocabulary Manager on both platforms with search (headword, reading, sentence, definition), book & date filters, full detail view (context, definitions, lookup count, curriculum level), inline personal note / `custom_definition` editing (synced via LWW `updated_at`), single & bulk delete with sync tombstones, one-click `"Send to Anki"`, and `"Export filtered CSV"`.
  - **Full Backup & Restore (`.yedubak`):** Shared pure-Rust streaming `.yedubak` ZIP exporter & SHA-256 verifier in **Settings → Storage** on both Desktop and Android (Profile & Data + Books default ON; Fonts/VN BGs, Audio, Dictionaries opt-in; never exports sign-in tokens or API keys). Restore inspects the manifest and verifies every SHA-256 checksum before offering **`Merge into current profile`** or **`Replace local profile`** (saving an automatic rollback `.yedubak` first).

### Changed

- **One-time Library re-analysis.** Because European text analysis (`crates/analysis/src/european.rs`) and coverage calculation (`src/anki.rs`) were updated for cross-platform parity, your Library will automatically re-analyse once in the background after updating.

## [2026.12.19.00] - 2026-12-19

### Added

- **Vocabulary exports** on desktop and Android. Save known words or words learned from reading as CSV or plain text. The combined list removes duplicates and preserves original spellings, including Traditional Chinese.
- **Seasonal effects** on desktop and standard Android. Throughout December, snow falls on Home, a thin layer of snow stays fixed on the cards, and the mascot wears a Santa hat. Turn both effects off in **Settings → Appearance**. Reduced motion keeps the card snow still and stops the falling flakes. The e-ink edition has no snow.

### Changed

- Desktop Vocabulary lists now fit more words in each row and render only the visible rows. Search marked words and names as you type, and press Enter to add an entry.
- The reader and table of contents use language-specific counts, including words for English, French, German and Spanish. Chapter counts exclude uncounted passages such as author notes.

### Fixed

- Plain-text imports in European languages preserve paragraph breaks, dialogue and verse while joining hard-wrapped prose more selectively.
- **Your Library will be re-analysed once** after this update to apply the text import changes.

## [2026.12.18.02] - 2026-12-18

### Added

- **Yedu Day (Wisteria)** pairs a pale lilac background with violet accents. **Yedu Night (Harvest Moon)** pairs deep indigo with warm gold. Both are available for the app and reader on desktop and Android.
- **Catppuccin Frappé and Macchiato** join Latte and Mocha as app themes.

### Changed

- The desktop toolbar’s **palette button** replaces the sun and moon toggle. Choose a theme directly from the menu, with colour swatches and a checkmark beside the current choice. The setup wizard and Settings offer the same choices on desktop and Android.
- **System · Yedu** is the default for new installations. It follows your device with Day and Night. **System · Catppuccin** uses Latte and Mocha. Existing light, dark and system preferences are preserved.

## [2026.12.18.01] - 2026-12-18

### Added

- **Reading Session Summary popup & Book Overview session history (synced over LAN & Dropbox) across desktop and Android.**
  - Shows a session summary card when you stop tracking in the reader (`P`, the one-click reader top-bar pause/play toggle, or the Stats sheet) or leave the reader — leaving the reader now always stops tracking and starts a fresh session on resume so it never double-triggers. Only appears for sessions longer than 5 minutes (respecting **Count listening as reading**) and is on by default with a synced toggle in **Settings → Reading** (and Android's in-reader Stats sheet).
  - Displays book cover, title, date/time range (plus merged-session badge), duration with reading/listening split, characters/syllables/words read, speed with delta vs. your 30-day average, book progress delta (`+X%`) and estimated time remaining, and your daily goal ring, status, and streak (or historical day totals for past sessions).
  - **Book Overview reading history:** Lists past sessions for each book (5 most recent + **View all** and average pace), merging consecutive sessions less than 15 minutes apart via shared `hanstat-reading-core` logic; clicking or tapping any session opens its full summary card.
  - **Cross-device sync:** Syncs session start/end book progress (`start_progress_bps` / `end_progress_bps`, with Android SQLite v6 → v7 migration) and the **Session summary popup** preference over both LAN and Dropbox.
- **First-Run & New-Language Setup Wizard across desktop and Android.**
  - Guides fresh installs (and manual re-runs from **Settings → System**, plus a compact mini-wizard when importing a book in a newly encountered language) through selecting studied languages, explicitly opting Yes/No into downloading analysis models (LTP, Kiwi, Sudachi), starter dictionaries, reader fonts, optional desktop AI/TTS models, vocabulary levels, Anki & Sync, and personalization (theme, daily goal, mascot).
  - Merges the Early Version notice into the Welcome step on brand-new installations.
- **Zero-download offline CJK analysis fallbacks.** Chinese (`jieba`), Korean (`korean-fallback`), and Japanese (`japanese-fallback`) books now analyze cleanly offline with zero automatic network downloads when full segmentation models are not installed, using distinct fallback cache identities so installing LTP, Kiwi, or Sudachi later automatically upgrades cached analysis.
- **Sync v3 category expansion & Android Saved Words parity (Dropbox & LAN).**
  - **New Default-ON sync categories** (auto-enabled on existing setups via zero-data-loss `v1/v2 → v3` config migration while preserving every existing toggle): Saved Words, Reading Plan, per-book Analysis Overrides, Hidden Recent books, Goal History, Custom Themes, Catalogue Registry (with deterministic auto-merge of independent editions via `rekeyed_books`), Anki Config (deck/model/template settings by name, excluding local URL/API key), Popup Settings, Reader Prefs, and Reading Speeds.
  - **New Opt-IN sync categories (`false` by default) & binary asset sync:** Layout across form factors (`sync_layout_across_form_factors`), Mascot & Goal Sound, Column Layout, Shortcuts, Custom Fonts, VN Backgrounds, and Dictionary Manifest / streaming compiled Dictionary Bundles (over both Dropbox `/assets/` and backward-compatible LAN asset transfer).
  - **Android Saved Words parity:** Added `SavedWordsStore` (`saved_words.db` with deletion tombstones and RFC 4180 UTF-8 BOM CSV export), a Save Word bookmark toggle in the Reader dictionary lookup sheet, and Saved Words CSV export in Vocabulary.
  - **Desktop manual series editor & grouped sync controls:** Added **Edit series…** in the Book menu (stored in `settings.json` without forcing re-analysis) with Reading Path `keep_series` support, grouped Desktop LAN/Dropbox sync chips into four titled sections, and gave active Android sync chips a crisp mauve outline, tint, and checkmark icon.

### Changed

- **Form-factor-scoped reader layout sync.** `font_size`, `margins`, `spread`, and `continuous_scroll` now sync independently per form factor (`desktop`, `mobile`, `ereader`) unless the opt-in **Layout across devices** toggle is enabled, while `vertical`, `sans_default`, and `theme` continue sharing across devices.
- **One-time Library re-analysis.** Because `src/analyze.rs`, `src/segment.rs`, `src/korean.rs`, `src/profile.rs`, and `crates/analysis/src/{japanese,korean}.rs` were updated for offline CJK fallback analysis and cache identities, your Library will automatically re-analyse once after updating.

### Fixed

- **Sync data-loss, delete-propagation, and duplication hardening across Dropbox and LAN.**
  - Stopped stale `shelf.read = false` from clearing read marks (unmarking now propagates strictly via `unmarked_read` tombstones), removed `fallback_ts` inflation so untouched defaults never overwrite customized peer settings, guarded concurrent disk state with atomic reload-merge-save and in-flight reader position / 8-second undo-delete checks, preserved per-book Android `ReaderDisplayStore` overrides, added `/devices/<id>_extra.json` sidecar overflow above 12 MiB, keyed multi-device position conflicts by `(book_id, device_id)`, and surfaced sync warnings in UI banners.
  - Added LWW state maps and deletion tombstones for vocabulary levels/words/names/word lists/lookups, single-session discards (`deleted_sessions`), cleared audio (`deleted_audio`), rekeyed books (`rekeyed_books`, including `reader-script.json`), saved-item content fingerprints (with real Desktop bookmark/passage offsets), stable custom-column UIDs so renames update in place without duplicating columns, obsolete Dropbox audio-pack cleanup after compaction, and one-time duplicate-session deduplication preserving pre-session day totals.
  - Fixed Android QR pairing to apply incoming tombstones before snapshotting local books/places and enable v3 defaults on newly paired devices.

## [2026.12.18.00] - 2026-12-18

### Added

- **European in-popup nested lookups & bilingual gloss fallback across desktop and Android.**
  - Shared context-aware `Engine::lookup_in_popup_context` infers dictionary `targetLanguage` (from `index.json` or title pairs such as `wty-de-en`, `Kaikki FR→EN`, `CC-CEDICT`, `Jitendex`, `KRDICT EN`), combines sentence-level language detection and diacritic cues, and falls back across installed dictionaries so words inside bilingual definitions, example sentences, and synonym/antonym pill chips resolve in the right language.
  - Each nested popup (desktop) and nested `LookupFrame` (Android) tracks its resolved language for gender badges, CEFR/HSK/JLPT/NIKL levels, Known/Name toggles, and Anki card creation, and suppresses empty frames on stray non-link Latin taps when no matching Latin dictionary is installed.
- **Language-grouped, named mascots across desktop and Android.** Added short display names for all 48 mascot designs and grouped the mascot picker by language (`zh`, `ja`, `ko`, `en`, `es`, `de`, `fr`) via shared `hanstat-reading-core` metadata.
- **Android offline Device TTS engine selector.** Lists installed Android `TTS_SERVICE` engines in Read Aloud settings (defaulting to the system engine) and shows a compact `TTS · <Engine>` source indicator in the live Read Aloud sheet.
- **Unified Android language picker & monochrome Anki icon.** Added shared active-language dropdown/chip controls across Android Stats, Vocabulary, Collection, and Settings, and added the monochrome Anki two-star icon across desktop and Android UI.

### Changed

- **Prepared desktop and Android auto-updaters for `yedu-*` releases.** Windows, macOS, and Android updaters now prefer upcoming `yedu-*` download archives, `yedu.exe`, `Yedu.app`, and `yedu-android*.apk` packages while falling back seamlessly to `hanstat-*` releases, keeping existing shortcuts, bundles, and app data intact across the transition.
- **Refreshed desktop, Android, and Flatpak branding metadata.** Standardized remaining HTTP `User-Agent` headers to `Yedu` / `Yedu-Android`, updated Flatpak and package descriptions for all 7 supported languages, and expanded branding guard tests to cover `crates/` and `android/` (Kotlin + XML).

### Fixed

- **Desktop European nested popups & Book Analysis standalone lookups.** Fixed `LookupKeyCloseTracker` dismissing the popup when tapping Shift over a word inside an open popup (or replacing a child popup), fixed Latin hover span deduplication across letters of a word, and fixed Book Analysis standalone word lookups (`lookup_book_word`) to pass the book's language and use context-aware Latin deinflection.
- **Android Visual Novel spoiler blur sizing & dictionary removal wording.** Measured exact `TextLayoutResult` word bounds for `VnSpoilerBlurPill`, updated the Yomitan dictionary removal confirmation prompt from "Hanstat" to "夜读", and wired the Android Updates screen's GitHub Releases link to the shared `reading-core` URL.

## [2026.12.17.05] - 2026-12-17

### Added

- **Spanish (`es`) reading, typography, dictionaries, and analysis across desktop and Android.**
  - **Language detection, word counting & extraction:** Auto-detects Spanish (`es` / `spa` / regional `es-ES`, `es-MX`, etc.) EPUB and TXT books alongside EN/DE/FR while keeping Portuguese/Italian/Dutch guards intact, with Spanish chapter heading detection (`Capítulo`, `Parte`, `Libro`, `Tratado`, `Prólogo`, `Epílogo`), word counting, and WPM reading speeds.
  - **Spanish Latin typography:** Enabled `hypher` Spanish hyphenation, Spanish dialogue *raya* (`—`) opening line-break protection (never stranding an opening dialogue dash at line end), `¿`/`¡` optical left hanging & non-splitting, angular quotes `«…»` without French inner spacing, and phonological Spanish hiatus/diphthong syllable counting.
  - **Clean-room Spanish deinflection, starter packs & gender badges:** Implemented `crates/reading-core/src/es.rs` with fused single/double enclitic pronoun stripping + orthographic accent restoration (`diciéndoselo` → `decir`, `dímelo` → `decir`, `vámonos` → `ir`/`irse`, `sentaos` → `sentar`), full regular/irregular/stem-changing/orthographic verb paradigms (including *vos*, *vosotros*, and imperfect/future subjunctive) with productive prefix projection, plural/gender/apocope/superlative/diminutive/`-mente` rules, reflexive multi-span lookup (`se dio cuenta` → `darse cuenta`, `se ha ido` → `irse`), `el`/`la` grammatical gender badges + optional gender colouring, and 3 `CC BY-SA 4.0` Kaikki starter packs (`Kaikki ES→EN`, `Kaikki ES→ES`, `Kaikki ES IPA`).
  - **Analysis, POS tagging, CEFR & readability:** Bundled quantized `UD_Spanish-GSD` int8 POS tagger (`data/es-pos-v1.hpos.gz`, 96.22% test UPOS), 18,000-lemma `CC BY-SA 4.0` Spanish CEFR list (`data/CEFR-es.tsv`), Spanish inflection supplement in `data/eu-forms.tsv.gz`, **Fernández-Huerta** + **Szigriszt-Pazos (INFLESZ)** / **LIX** readability scores, calibrated Qwen3.5-4B Spanish writing-style rubric, lemma-aware `Ctrl+F` search, and word highlights.
  - **Read Aloud, translation, Anki & Android parity:** Added Spanish abbreviation-safe TTS splitting, Azure Neural voices for Spain and Latin America (`es-ES`, `es-MX`, `es-US`, plus all GA `es-*`), Desktop Qwen3-TTS `"spanish"` + Castilian & Latin American VoiceDesign presets, user-selectable Android Device TTS Spanish accent (`Auto / es-ES / es-MX / es-AR / es-CO / es-US`), Hy-MT3 `TranslationTarget::Spanish`, `"Español"` Anki profile with `{gender}`/`{article}` (`el`/`la`) and article-stripping on import, and full Android Kotlin + UniFFI parity.
- **English, German, French, and Spanish mascots (Designs 25–48) with voice clips & encouragement lines.** Added 24 new mascot designs (day/night artwork) with English, German, French, and Spanish encouragement, late-night, and daily goal-met lines plus male and female voice clips across desktop and Android.
- **Automatic Yomitan dictionary language detection & manual language override across desktop and Android.** Infers the source language of unspecified-language term and frequency dictionaries using sampled headwords/readings, a Latin vocabulary classifier, and `SRC-TGT` title heuristics at import time, and adds a per-dictionary language override in Settings that rebuilds lookup/reading indices in place without re-importing and persists across dictionary updates.

### Changed

- **One-time Library re-analysis.** Because `crates/analysis/src/european.rs`, `crates/analysis/src/reader_words.rs`, and `crates/reading-core/src/extract/` were updated for Spanish support and European word-highlight fixes, your Library will automatically re-analyse once after updating.

### Fixed

- **Android & desktop Latin lookup highlight alignment and multi-span highlighting.** Android now uses Rust's `extraSpansUtf16` (supporting multi-span discontinuous verbs like `ruft … an`), updates `selectionPosition`/Tools/Anki cloze offsets to the resolved span, and recognizes non-ASCII Latin letters (`é`, `ç`, `ü`, `ß`, `ñ`, etc.) in `NativePageView.isWordToken` — fixing shifted highlights on accented words (`Médor`), hyphenated words (`est-ce`), apostrophe words, and line-wrapped hyphenated words (`chil-`/`dren`). On desktop, skipped the non-context lookup cache for Latin hover lookups and routed nested Latin child-popup lookups through `lookup_latin_context_coalesced`.
- **European reader vocabulary underlining (`highlight_european`).** Split multi-paragraph chapter text on paragraph boundaries so each paragraph starts a fresh sentence context and German separable verbs never pair across paragraphs, kept spelled-out numbers (`deux`, `trois`, `six`), stopped skipping words on POS-tagger `PROPN` predictions, and tightened European hyphen/underscore tokenization.

## [2026.12.17.04] - 2026-12-17

### Added

- **DuChinese reading-fit (known-word coverage) estimates across desktop and Android.** Estimates known-word percentage for DuChinese courses and articles using the same segmentation, name exclusion, and `skip_hapax` rules as Book Analysis, with `Stories`/`Courses`/`Articles` kind filters, **Best fit** sorting, coverage badges, zero-network recomputation over cached chapters, and rate-limit-aware background estimation with pause/resume.

### Changed

- **Unified 6-language architecture (`zh`, `ko`, `ja`, `en`, `de`, `fr`) replacing legacy binary `isKorean` paths across desktop and Android.** Migrated core Rust (`hanstat-reading-core`, `hanstat-analysis`, `hanstat-dict`), desktop (`Report`, `Stats`, report/collection exports, LAN/Dropbox vocabulary sync, reading stats, font fallbacks, and LastingTales language suggestions), the Android UniFFI bridge, and Android Kotlin (`VocabularyStore`, `ReadingStatsStore` SQLite v4 → v5 with `lookups.lang` and indexed `sessions.lang`, `LanProtocol`, `AnkiDroidStore`/`AnkiTemplates`, `BookAnalysis`, `StatsScreen`, `VocabularyPreview`, `ActivityPreview`, `CollectionImageExport`, per-language WPM/CPM speed settings, and Reader lookup/highlights/TTS/quote export) to explicit per-language buckets while preserving backward compatibility with existing data and older sync peers.
- **One-time Library re-analysis.** Because `src/analyze.rs` and shared analysis/coverage modules were updated, your Library will automatically re-analyse once after updating.

### Fixed

- **Yomitan/Wiktionary (`wty`) deinflection redirects and `non-lemma` ranking across desktop and Android.** Filtered Yomitan deinflection-redirect-only glossary entries (`[["lemma", ["inflection"]]]`) out of displayed popup senses (including lazy-styled Android entries and Korean dictionaries) while following their redirect targets as fallback lemmas, ranked `non-lemma` entries below real deinflected lemmas in European lookups, and dropped empty non-unlisted popup groups.
- **European reader highlights for inflected known words.** `highlight_european` now matches both lemmatized and normalized surface forms against known vocabulary and saved names, so marking an inflected word known suppresses its unknown highlight cleanly.
- **Japanese, English, German, and French report exports, vocabulary sync, and Android analysis defaults.** Fixed report headings/labels, per-language synced word lists, and Android Book Analysis fallback speeds and Names tab copy that previously fell back to Chinese defaults.

## [2026.12.17.03] - 2026-12-17

### Added

- **Desktop Reader Focus mode & unified overlay system.** Added opt-in **Focus mode** (`F`, `Aa → Layout`, `Settings → Reader`, or top-bar `•••`) to auto-hide the Reader toolbar and reveal it on top-edge hover, floating bottom-right toasts visible inside the Reader and above modals (with automatic 4-second expiry), Reader back-stack navigation (`Back`/`Esc` returns to `Library`, `Book`, or `Home`), modal return-stack across Settings and child dialogs, and bundled **Inter Medium (500)** (`Inter-Medium.ttf`) so medium UI weights render genuinely.
- **Android adaptive tablet/foldable layouts, splash screen & predictive back.** Added `YeduListDetailLayout` (`material3-adaptive`) with hinge-aware foldable splits and resizable side-by-side panes on wide screens, side-docked Reader dictionary lookup sheets on wide displays, Material 3 `core-splashscreen` launch screen, and Android predictive back gesture support (`PredictiveBackHandler`).

### Changed

- **Decluttered desktop UI & Settings/Vocabulary consolidation.**
  - **Shell & modals:** Turned `Vocabulary` into a single-click toolbar toggle, cleaned up the `Help` menu, routed `Import audio package…` directly to the `.hbook` file picker, quieted the bottom status bar, and standardized all modals onto a shared `modal_frame` with sticky footers and uniform close/cleanup handling.
  - **Settings & Vocabulary:** Grouped the Settings rail into 4 sections; consolidated all Anki card creation, collection tracking, FSRS maturity, and searchable `uniform_list` deck/field filters into a 3-tab **Settings → Anki** page; split **Settings → Dictionary** into `Popup | Installed | Starter`; expanded only the active **Read aloud** provider with collapsible `Engine details`; folded `Data folder` + 4 collapsible model groups into **Storage & models**, `How analysis works` into **About & updates**, and Chinese `Traditional ↔ Simplified` matching onto **Vocabulary → Overview**; streamlined **Vocabulary** to 7 pages with a language dropdown, Chinese curriculum switcher (`HSK 3.0 2025/2021`, `HSK 2.0`, `TOCFL`), and two-step confirmations for destructive actions.
  - **Reader & Dictionary popup:** Replaced the long scrolling `Aa` sheet with a tabbed `Layout | Text | Theme` (+ conditional `VN`) popover with Bottom Bar controls in `Layout`, moved `Voice settings…` inside the Read Aloud popover, slimmed the `Stats` popover, collapsed empty Reader footers, added click-outside dismissal + `×` headers, and compacted the Dictionary popup with a single quiet counts/lookups line, full-width dictionary section bars, shrink-to-fit short entries, and harmonic-mean frequency default for new installs.
  - **Home, Library & Book views:** Slimmed the Hero card to 2 actions + `•••`, calmed Recently Read hover states, flattened Lifetime Totals and Coverage Milestones, defaulted fresh Library tables to 7 core columns (preserving existing saved `library-columns.json` layouts verbatim), replaced the 6 inline difficulty chips with a `Difficulty ▾` picker, added Select-All and a grouped Columns drawer, simplified the Book header to `Read`, `Export ▾`, and `⋯`, and added actionable empty states.
- **Android Material 3 design system & Catppuccin harmonization.** Harmonized Android Mocha/Latte palettes with desktop (Mauve primary, Blue secondary, Teal tertiary), standardized `YeduShapes` and dual OLED/LCD vs. E-Ink surface specs (`YeduSurfaceSpec`), refined Home and Library (`Books | Path | Catalogues` sub-tabs, Material 3 bottom sheets, and `SnackbarHost` undo bars), and migrated LastingTales token synchronization to `ReentrantLock`.

## [2026.12.17.02] - 2026-12-17

### Added

- **English, German, and French reading, typography, dictionaries, and analysis across desktop and Android.**
  - **Language detection, word counting & TXT/EPUB extraction:** Auto-detects English (`en`), German (`de`), and French (`fr`) books (with Windows-1252/Latin-1 TXT support, hard-wrap paragraph unwrapping, EN/DE/FR chapter heading detection, and preserved regional locales such as `en-GB`/`fr-CA`). Displays word counts and **WPM** reading speeds while keeping exact byte/character progress offsets.
  - **Print-grade Latin typesetting & curated OFL fonts:** Shared Knuth–Plass inter-word justification with `hypher` hyphenation (`en`, compound-aware `de-1996`, `fr`), hyphen-ladder (`< 3`) & penultimate-line penalties, multi-run inline italic/bold/small-caps shaping, ligature-safe visual hyphenation, optical margin hanging, automatic French narrow no-break spacing before `; : ! ? »` and after `«` (skipped for `fr-CA`), German `„…“` and `»…«` quotation rules, widow/orphan control, and 6 one-click SIL `OFL-1.1` variable reader fonts (**Literata**, **EB Garamond**, **Source Serif 4**, **Lora**, **Source Sans 3**, **Atkinson Hyperlegible Next**).
  - **Context-aware dictionaries, clean-room deinflectors, German separable verbs & compounds:** Case-aware and diacritic/US↔UK-tolerant Yomitan indexing, 8 live Kaikki/Wiktionary starter packs (`EN→EN`, `DE→EN`, `DE→DE`, `FR→EN`, `FR→FR`, plus IPA packs, `CC BY-SA 4.0`), bidirectional **German separable verb resolution** (`ruft … an` ↔ `anrufen` with multi-span highlighting and preposition-trap guards), German compound decomposition, French elision/enclitic/passé-simple & reflexive lookup, English phrasal verbs, `der`/`die`/`das` & `le`/`la` gender badges, and optional noun gender colouring (off by default).
  - **Pure-Rust POS-guided analysis, CEFR bands, readability & lemma tools:** Bundled quantized UD-trained POS taggers (lazy-loaded on first European book, zero cost otherwise), German-aware proper-name discovery (rejecting compound nouns), `CC BY-SA 4.0` CEFR A1–C2 frequency bands (Book Overview, Vocabulary Manager, and popup `≈ CEFR` badges), fast readability formulas (Flesch–Kincaid, Flesch–Amstad, Wiener Sachtextformel WSTF 1, Kandel–Moles, LIX), Qwen3.5-4B EN/DE/FR writing-style rubrics, multi-span unknown/Anki word highlights, and lemma-aware **Ctrl+F** search.
  - **Anki, Read Aloud & configurable translation:** Added `"English"`, `"Deutsch"`, and `"Français"` Anki profiles with `{gender}`, `{article}`, `{lemma}`, `{inflection-trace}`, and multi-span `{sentence}` bolding (`Er <b>ruft</b> seine Mutter <b>an</b>.`), abbreviation-safe Western TTS sentence splitting with Azure Neural and Android System TTS voices, and a configurable **Inline translation target** setting (never self-translating English→English).
- **Audiobook chapter selection & Local Qwen3-TTS `.opus` audiobook export across desktop and Android.** Added an **Export Audiobook** dialog with per-chapter cached-audio indicators, audio source/voice selection, **With audio / All / None** chapter checkboxes, optional `.srt`/`.vtt` subtitle toggles, and pure-Rust lossless chaptered Ogg Opus (`.opus`) export with embedded chapters and cover art alongside `.mp3`.

### Changed

- **One-time Library re-analysis.** Because the shared analyzer and vocabulary tables were updated to add English, German, and French support, your Library will automatically re-analyse once after updating.

### Fixed

- **Audiobook export producing no files.** Fixed audiobook export skipping Local Qwen3-TTS (`.opus`) caches, failing on legacy caches without `profiles/*.json` or mismatched voice slots, splitting English/German/French sentences differently from Read Aloud, failing on book titles with characters invalid in filenames (`:`, `/`, `?`, `*`, etc.) or trailing dots, and dropping extra files in multi-file EPUB 3 SMIL overlays.

## [2026.12.17.01] - 2026-12-17

### Fixed

- **Desktop reader settings reset after updating from older versions.** Accepted legacy PascalCase `ko_breaks` (`Auto`, `Syllables`, `Words`) and `ko_indent` (`None`, `AfterHeading`, `EveryParagraph`) values in `reader.json` written by pre-GPUI builds, and hardened `ReaderPrefs` and `PopupConfig` loading to fall back per field instead of discarding the entire settings file if a single field fails to parse.
- **Preserved legacy desktop theme, highlight, popup, Anki, and Read Aloud settings on upgrade.** Mapped legacy `oled-black` reader theme IDs to `black`, kept pre-GPUI reader word-highlight settings (`words.mode`), restored one-time migration of popup/Anki settings from `reader.json` and legacy `korean_deck` profiles, and preserved legacy flat Read Aloud voice/rate/DuChinese preferences.

## [2026.12.17.00] - 2026-12-17

### Added

- **Korean mascots (Designs 19–24) with Korean voice clips & encouragement lines.** Added six new Korean mascot designs (day/night artwork) with Korean encouragement, late-night, and daily goal-met lines plus male and female Korean voice clips across desktop and Android.
- **Configurable Anki duplicate checking & duplicate override across desktop and Android.** Added per-language **Duplicate scope** (`Deck` vs. `Collection`) and **Allow duplicates** settings on both platforms. On desktop, clicking a duplicate card badge opens Anki's Card Browser for that term and Shift+clicking adds a duplicate anyway; on Android, long-pressing or using the card editor allows adding a duplicate anyway.

### Changed

- **Smooth Visual Novel typewriter reveal without line jumping.** Visual Novel mode on both desktop and Android now lays out the full slide up front and reveals characters at paint time, eliminating mid-sentence line jumps and reflows during typewriter playback.

### Fixed

- **Frequency dictionaries disappearing on Android & language/format handling.** Fixed pre-2026.12.15 Android dictionary migration silently dropping reading-less frequency entries, updated Yomitan frequency parsing to accept optional `"reading"` fields and decorated string values (such as `"#1,234"` and `"42㋕"`), upgraded unspecified-language dictionary detection (`Store::guess_lang`) to sample up to 64 entries with title-heuristic fallback instead of relying on a single hash-minimum entry, normalized Japanese katakana/hiragana frequency readings, and fixed Android `setFreqSort` passing dictionary titles instead of IDs. *(Users whose Android frequency dictionaries already migrated with 0 entries on `2026.12.16.xx` can re-import those frequency ZIPs to restore them.)*
- **Android scoped-storage dictionary ZIP imports.** Memory-map open document-picker file descriptors directly via `install_bytes` instead of re-opening `/proc/self/fd/N` (which Android scoped storage / SELinux blocks), and clean up interrupted `.import-*` temporary files on recovery.
- **Android lookup highlight range & Japanese Anki duplicate checks.** Synced the reader's active lookup highlight to the dictionary's actual matched UTF-16 span once results load, and fixed Android Anki duplicate detection on Japanese books to check the Japanese profile/deck rather than treating Japanese as Chinese.

## [2026.12.16.02] - 2026-12-16

### Changed

- **Cleaner, more compact dictionary popup entries across desktop and Android.** Short glossary bullet lists (such as Jitendex senses and CC-CEDICT short gloss runs) now pack cleanly onto semicolon-separated lines, standalone tag rows render as compact rounded mini-chips, `forms` lists appear inline (`forms 見る · 観る · 視る`), Jitendex cross-reference glossaries and `Note` / `Language of Origin` boxes fold onto single lines, example sentences and notes get subtle left accent bars, and attribution footers (`JMdict | Tatoeba`) render small and muted.

### Fixed

- **Tag-prefixed dictionary CSS selectors & missing inline spacing.** Fixed the shared glossary stylesheet engine dropping tag-prefixed attribute rules (such as Jitendex `span[data-sc-content="part-of-speech-info"]` and CBDB `span[data-sc-cbdb="..."]`) and ignoring inline horizontal margins and flex/grid gaps — fixing concatenated tags like `expadjective`, missing spaces in cross-references like `See also頭のおかしい` and footnote markers, and lost circled sense numbers (`①`, `②`, `③`) in multi-sense entries.
- **Android fullscreen stat-tracking toggle overlap.** Moved the reader's `displayCutout` inset from the outer screen container onto the reader viewport and control bars so the floating `⏸`/`▶` tracking button tucks up into the empty top-right cutout/status-bar band above the text when controls are hidden.

## [2026.12.16.01] - 2026-12-16

### Added

- **Full UAX #50 vertical text orientation across desktop and Android.** Added Unicode 18.0 `Vertical_Orientation` (`U`/`R`/`Tu`/`Tr`) with grapheme-cluster (`gc=Me`) support across the shared composer, desktop GPUI reader, Android Canvas reader, and quote export. Accented Latin, Greek, Cyrillic, arrows, math operators, and lone rotated punctuation now orient properly in vertical text; OpenType `vert` is applied first with automatic 90° clockwise fallback for `Tr` marks like Japanese `ー` and `：`/`；`.
- **Vertical `！？`/`！！`/`？？` 1-em pairing & seamless vertical dashes.** Exact two-mark fullwidth pairs (`！？`, `？！`, `！！`, `？？`) set as a single 1-em upright glyph (`⁉`, `⁈`, `‼`, `⁇`, with halfwidth fallback), and consecutive vertical dashes (`——`, `――`, `──`) join seamlessly without hairline gaps on both desktop and Android.
- **EPUB typography polish.** Added wavy underlines (`text-decoration-style: wavy` / 书名号甲式) with 1/8-em separation between adjacent underlined spans, superscript/subscript rendering with base-character binding (`<sup>`/`<sub>`), CSS `word-break: keep-all | break-all` support for Korean paragraphs, Traditional vs. Simplified Chinese font fallback separation on desktop, and top-of-page widow / vertical heading & orphan protection on Android.

### Changed

- **Spec-compliant CJK & Korean line breaking, squeezing, and justification.** Upgraded the shared composer against JLREQ, CLREQ, KLREQ, and UAX #50: two-sided blank probing for middle dots (`・`) and Traditional centered punctuation (`，。、`) next to brackets, Tier 0 half-width line-end punctuation trimming, Japanese `。「` full-stop protection, tiered justification expansion that never stretches inside forbidden kinsoku positions or group-ruby bases, Pinyin solid-centered ruby spacing with inter-run gaps, JLREQ §3.3.8 ruby overhang limits, and full kinsoku/currency/sign/decimal/くの字点 rules.
- **One-time Library re-analysis.** Because shared character-classification and Aozora extraction tables were updated, your Library will automatically re-analyse once after updating.

### Fixed

- **Vertical `()[]`, `ー`, and curly quotes.** Fixed invisible ASCII `()[]` in desktop vertical sideways runs, overlapping fullwidth brackets on Android, horizontal `ー` in Android vertical Japanese body and ruby text, and inverted/forced `“”`/`‘’` quote conversion (now following UAX #50 §3.2.4 for Simplified Chinese only while keeping English contractions like `don’t` intact).
- **Paragraph indentation across Japanese, Chinese, and Korean.** Unified indentation on the shared `para_indent_em` rule: fixed Android indenting Japanese paragraphs by 2 em instead of 1 em (and ignoring opening brackets and hanging indents), fixed Android horizontal `koIndent` being ignored on TXT and EPUB books, fixed 2 em vertical Korean indents on both platforms, fixed desktop vertical Chinese/Korean double-indenting `　　` to 4 em and dropping block structure, and honored explicit CSS `text-indent: 0`.
- **Ruby & emphasis marks.** Wired Android vertical ruby (and horizontal ruby splitting across lines) to the shared `place_ruby`/`ruby_size`/`split_ruby` engine, removed uneven per-line `rubyExtra` spacing on Android, fixed horizontal Chinese emphasis dots (着重号) to render underneath by default while honoring CSS `over`/`under`, switched vertical Chinese emphasis dots to round dots (`●`/`○`) instead of Japanese sesame marks, prevented ruby and emphasis dots from overlapping on the same base text, honored `text-emphasis-color` on desktop, and fixed Aozora `左に` emphasis across all 9 styles.
- **Korean composer & settings.** Fixed Korean word-space justification next to punctuation, enabled 20% space shrinking in all Korean break modes, fixed full-width quote/bracket spacing and `ko_break_ok` across `Words`/`Syllables`/`Auto`, restored optical line-head alignment for full-width Korean brackets, fixed desktop typography setting cache invalidation, and hid the no-op CJK–Latin spacing toggle on Korean books.
- **Desktop vertical CSS & quote export.** Rendered inline EPUB CSS spans (colour, background, underline, strikethrough) in desktop vertical mode, removed the Japanese-only gate on desktop horizontal alignment/insets, clamped desktop vertical ruby to the hanmen bounds, and upgraded desktop quote export to use the shared composer and UAX #50 orientation.

## [2026.12.16.00] - 2026-12-16

### Added

- **Japanese reading and analysis.** Drop Japanese `.epub` or `.txt` books (including Aozora Bunko ruby texts in Shift_JIS, EUC-JP, or UTF-8) into your Library on desktop and Android. 夜读 downloads SudachiDict core on demand (under **Settings → Storage & models** on Android) for morphological analysis, lemma-based vocabulary coverage, JLPT N5–N1 and school kanji grade breakdowns, Jiten Novel frequency ranks (with approximate `≈ N5–N1` bands for words outside the JLPT lists), and recommended character-name detection.
- **Japanese reader typography, vertical layout, and word features.** Japanese books open in vertical layout by default with JLREQ kinsoku, OpenType `vert` punctuation compression, tate-chu-yoko, quarter-turned sideways Latin in vertical text, emphasis dots (傍点), and book ruby placed without shifting lines. Generated furigana (`Unknown only`, `All kanji`, or `Off` under **Aa** and **Settings → Reader**) shows readings above or beside unknown kanji words and names without changing line height, while book ruby always wins. Unknown-word highlighting and **Ctrl+F** / reader search match inflected forms by lemma (searching `食べる` finds `食べた` and `食べていた`).
- **Japanese pop-up dictionary, pitch accent, and kanji entries.** Opening a Japanese book installs Jitendex once by default when no Japanese dictionary is installed. Lookups combine a full Japanese deinflector with Sudachi context hints (including mid-word inflection points), display pitch-accent contours and downstep patterns (`平板`, `頭高`, `中高`, `尾高`) with optional pattern colouring when a pitch dictionary is installed, show kanji-bank entries (on/kun readings, meanings, strokes, grade, JLPT, and frequency), and fall back to bundled Jiten Novel frequency badges when no Japanese frequency dictionary is installed. Both desktop and Android support pitch accent and kanji dictionary sections, with toggles in **Settings → Dictionaries** on Android.
- **Japanese Anki, Read Aloud, translation, and writing-style rating.** **Settings → Anki** on desktop and Android adds a **日本語** / **Japanese** tab with `{furigana}` / `{furigana-plain}` (`漢字[かんじ]`, auto-mapped to `ExpressionFurigana` / `furigana`) and `{pitch}` / `{pitch-accent}` / `{pitch-accent-positions}` / `{pitch-accent-categories}` markers. Read Aloud supports Japanese Azure voices (`ja-JP-NanamiNeural` default), Android `Locale.JAPANESE`, and local Qwen3-TTS (`ono_anna`). Offline sentence translation detects Japanese and translates to English. Local writing-style rating adds a Japanese prose rubric alongside Lee–Hasebe readability metrics.
- **Japanese mascots.** Added seven Japanese reading companions (Samurai, Onmyoji, Kabuto, Miko, Kitsune, Sakura, and Hinako) with Japanese male and female voice lines on desktop and Android.
- **Desktop MP3 audiobook export.** Export books or chapters with generated Read Aloud or native audio as `.mp3` audiobooks with `.srt`/`.vtt` subtitles from the Book view (**MP3 Audiobook**) or the Reader's Read aloud bar (**MP3…**).
- **Desktop downloadable reader fonts.** Download curated Chinese, Korean, and Japanese fonts (including LXGW WenKai, Gowun Batang/Dodum, Klee One, Shippori Mincho, and Noto Serif/Sans CJK) directly from **Aa → Downloadable fonts**.
- **Desktop library & reading path upgrades.** Filter the Library by **All**, **Unread**, or **Read** (with sort column, direction, and read filter saved across restarts), export a shareable PNG summary card of your library collection (**Export PNG…**), and tune the Reading Path **Lookahead** multiplier.
- **Desktop Korean reader typography settings.** Added **Korean line breaks** (auto word-aware breaking) and **Korean paragraph indent** options under **Settings → Reader**.
- **Desktop catalogue & sync tools.** Browse EPUB/TXT files in your Dropbox App Folder to manually download or upload individual books, sign in to JJWXC natively (including phone/email new-device verification codes, with WebView fallback), download DuChinese chapter audio directly from the catalogue, and estimate difficulty for Duru books before downloading.
- **Desktop resizable dictionary popup.** Drag the edge of the reader's dictionary popup to adjust its width.
- **Android Library, Reading Path, and Library Stats parity.** Sort and filter the Android Library by custom columns (with an **Undo** option after deleting a column), use fuzzy/accent-aware search across titles, series, and custom columns, and view desktop-parity **Library Stats** (vocabulary coverage curve, unique words/characters, word spread, and Japanese language tab) and **Reading Path** planning (**Keep series together**, **Lookahead** multiplier, study counts, and before/after coverage steps).

### Changed

- **Unified `reading-core` engine for desktop and Android.** Consolidated almost all non-UI application logic from separate desktop Rust and Android Kotlin implementations into the shared `hanstat-reading-core` (and `hanstat-dict` / `hanstat-analysis`) Rust core — cutting tens of thousands of lines of duplicate code so desktop and Android stay in lockstep across:
  - **Reader & typography:** East Asian vertical/horizontal typesetting (`typeset`), OpenType font scanning and script classification, reader themes and EPUB dark-mode colour flipping, Visual Novel slide slicing, word highlighting, and quote export.
  - **Dictionaries & languages:** Yomitan dictionary import, lookup, pitch-accent/kanji handling, and glossary styling (`hanstat-dict`), Japanese and Korean deinflection, Pinyin syllable splitting, Simplified/Traditional conversion, and accent/lemma-aware search.
  - **Library & learning:** Vocabulary knowledge and known-word aggregation, library statistics and coverage curves, reading-path planning, series grouping, custom columns, reading stats, and Anki card template rendering.
  - **Audio, sync, catalogues & extras:** Chapter audio/SMIL alignment and TTS sentence splitting, downloadable model/font manifests, LAN PAKE pairing and sync protocol, Dropbox sync conflict resolution and tombstones, DuChinese / Slow Chinese / JJWXC / Duru catalogues, LastingTales, mascots, and update version checking.
- **One-time Library re-analysis.** Because the analysis and coverage code was updated and consolidated for Japanese and shared desktop/Android parity, your Library will automatically re-analyse once after updating.

### Fixed

- **Default dictionary auto-install on desktop.** Restored automatic one-time installation of default dictionaries (CC-CEDICT for Chinese, KRDICT and Korean pronunciations for Korean, and Jitendex for Japanese) when opening a book with no word dictionary for that language.
- **Japanese popup lookup & Aozora fixes.** Words are now tracked, counted, and marked known under their lemma key while keeping the surface text for Anki clozes; fixed `ていく`/`てく` deinflection overmatching `ていた`; fixed Aozora ruby on gaiji without code points, heading indents (`字下げ`), and line breaks inside horizontal group ruby.
- **Android DuChinese session storage & rate limiting.** Encrypted stored DuChinese cookies with Android Keystore AES-GCM and improved handling of DuChinese rate limits.

## [2026.12.14.01] - 2026-12-14

### Added

- **Drag dictionaries into order.** Under **Settings → Dictionary** on desktop and **Settings → Dictionaries** on Android, drag a dictionary by its ≡ handle to move it. Each dictionary also shows its position number: click or tap the number, type a new position and press Enter or **Move**. Position 1 is shown first in the popup. The ▲ and ▼ buttons on desktop still work. On Android, TalkBack offers **Move up** and **Move down** on the handle.
- **App icon.** Pick one of five designs under **Settings → Appearance → App icon**. On Windows it shows on the window, taskbar and Alt+Tab, while pinned shortcuts keep the default. On macOS it shows in the Dock while 夜读 is open. On Android the launcher icon changes after you leave the app.

### Fixed

- **Updated dictionaries keep their place.** Updating a dictionary such as CC-CEDICT, whose name includes its revision, no longer moves it to the bottom of the list. On Android it also keeps its on/off state, **Start collapsed** and its use for frequency sorting. LAN and Dropbox sync now match dictionaries across revisions, so an update on one device no longer pushes the dictionary to the bottom on the other. If a dictionary already moved to the bottom, drag it back once.
- **LastingTales.** Posting to a journey that was finished or dropped on LastingTales now unlinks it and shows LastingTales' own message.

## [2026.12.14.00] - 2026-12-14

### Added

- **Simplified/Traditional switch in the reader.** In Chinese books, **Aa → Script** on desktop and Android shows a button for the script the book isn't written in: 简 for a Traditional book, 繁 for a Simplified one. The first click converts the whole book on your device, offline. The built-in converter made about 60–70% fewer mistakes than OpenCC in tests on novels, for example with 著/着, 乾/干/幹 and 髮/發. Click again to go back to the original. Search and Read aloud follow what is shown. Word counts, known words, levels, highlights, the dictionary popup and Anki cards keep using the book's own text. Traditional uses the common forms 台, 秘 and 了解 by default; pick 臺, 祕 and 瞭解 under the button instead. Each book remembers whether it is switched, and LAN and Dropbox sync carry that to your other devices.

## [2026.12.13.04] - 2026-12-13

### Added

- **Reading tracking button on Android.** The top-right corner of the reader shows ⏸ while your reading time is tracked and ▶ while it is paused. Tap it to switch. The button stays in the corner when the reading controls are hidden.
- **Hide vocabulary levels.** Turn off **Show vocabulary levels** under **Settings → Dictionary** on desktop or **Settings → Dictionaries → Popup header** on Android to hide level badges such as "HSK 5", "TOCFL Level 1" or "NIKL 2" under the headword.
- **Sentence keys for desktop Read aloud.** While Read aloud is playing, press **Shift+←** or **Shift+→** to go to the previous or next sentence. Change the keys under **Settings → Shortcuts**.

## [2026.12.13.03] - 2026-12-13

### Added

- **Desktop Read Aloud.** Open **Read aloud → Select chapters** to pre-generate any combination of chapters. The current chapter starts checked. Use **All** or **None** to change the whole selection.
- **Chapter audio in Contents.** A speaker and voice name appear beside the character count for chapters with complete audio. Hover to see all available voices. The chapter picker shows the same indicators.
- **Desktop Anki settings.** Search destination decks and note types by name when configuring cards.
- **Developer tools.** The source repository now includes scripts to train, pause and resume a Chinese character conversion model locally. Reader conversion is unchanged.

## [2026.12.13.02] - 2026-12-13

### Added

- **Desktop library columns.** Open **Library → Books → Columns** to show, hide or reorder columns. Compare books by time left, characters read, listening time, reading sessions, days read, date read or unique unknown words per 1,000 characters. Click a heading to sort.
- **Books marked read on Android.** Open **Vocabulary → Words → Learned** to see which books contributed words and how many each contributed. Choose **Unmark** to remove a read mark even after the book has left your library.

### Fixed

- **Read marks across devices.** Sync now remembers when you unmark a book so an older copy on another device cannot restore the mark. You can still mark the book as read again. Update both devices to use this fix.

## [2026.12.13.01] - 2026-12-13

### Added

- **Shareable book reports on desktop.** Preview a 3,600-pixel-wide PNG in Catppuccin Latte, Frappé, Macchiato or Mocha. The new design pairs the cover and an illustrated landscape with text statistics, coverage targets, word lengths and ranked words.
- **General and Personal reports.** General opens by default and counts the selected sections without personal dictionaries, known-word lists or script folding. Personal adds reading speed and estimated time, plus vocabulary sources, coverage, difficulty and unknown words when available.
- **Reading dates on desktop and Android.** Set start and finish dates when marking books as read, including multiple books at once. Edit the dates later or remove the read mark. Activity charts spread untracked characters across the selected dates without adding reading time or changing measured speed and daily goals.

### Fixed

- **Reading activity.** Books that share a day now occupy separate timeline rows. Activity totals distinguish characters from marked books from those recorded in reader sessions.
- **Android daily goals.** The progress bar and celebration now require every enabled reading target to be met.
- **Desktop vocabulary statistics.** The library coverage curve now counts names consistently so it stays within 100%.

## [2026.12.13.00] - 2026-12-13

### Added

- **Popup frequencies on desktop and Android.** Each frequency dictionary gets its own colour from the popup theme. Show every matching list or enable **Use harmonic mean** to combine the first positive rank from each dictionary into one badge. The E-Ink edition keeps its monochrome styling.
- **Dictionary names on desktop and Android.** Turn off **Show dictionary names** to hide source names on definitions and frequency badges. Ranks, tags and expand controls remain visible.
- **Nested lookups on Android.** Tap Chinese or Korean text in definitions, examples, headwords and alternate forms to look up words up to three levels deep. Back restores the previous entry, scroll position and expanded examples.
- **Read Aloud in the Android popup.** Replay, play or pause, and skip to the next sentence from the compact toolbar. Play starts at the selected sentence when playback is idle. Tools stays on the right.

### Changed

- **Desktop settings.** AnkiConnect card setup now lives alongside collection tracking in the Anki settings. The two features have separate switches. Chinese and Korean reading speeds can be adjusted one character per minute at a time.
- **Desktop text fields.** Settings, vocabulary and quote cards now use the same themed inputs and focus borders.

## [2026.12.12.06] - 2026-12-12

### Added

- **Visual Novel mode on desktop and Android.** Choose Wisteria, Afterglow, or Moon Gate independently of the background. Each book remembers its own choice of chapter illustrations, seven included scenes, an imported image, or a solid color from the reader theme.
- **Moon Gate framing.** Drag the artwork inside the circle to choose which part to show. The reader saves the framing separately for each book and image.
- **Reading controls.** Show speaker names when the text identifies them, enable scene crossfades, or use Auto to advance after a reading delay or when narration finishes.

### Fixed

- **Text per slide.** Two- and three-sentence groups now span short paragraphs. You can also show one sentence or a whole paragraph and keep quoted dialogue together.
- **Desktop reader.** Fixed a crash when opening EPUB chapters with embedded line breaks and kept Moon Gate artwork inside its circular frame.

## [2026.12.12.05] - 2026-12-12

### Fixed

- **Anki `{sentence-audio}`, `{audio}`, and Yomitan handlebars (Desktop & Android).** Restored desktop `{sentence-audio}` extraction from DuChinese, `.hbook`, and EPUB 3 SMIL native chapter narration (with silence trimming, split-clause merging, and Ogg Opus encoding) plus cached/synthesized Read Aloud TTS fallback and `{audio}` word clips via AnkiConnect `storeMediaFile`. Restored full Yomitan HTML `{glossary}` / `{main-definition}` / `{glossary-first}` rendering (including collapsed dictionaries), `{expression}` vs `{cloze-body}` separation for inflected/variant forms, Korean IPA `{reading}` / `{ipa}`, HTML-escaped single-pass template expansion, exact hovered-occurrence sentence/cloze extraction, `{frequencies}` HTML lists, `floor()` `{frequency-harmonic-rank}`, case-insensitive `{single-frequency-NAME}`, and `SentenceAudio` / `Audio` default field mappings. On Android, prioritized native DuChinese/SMIL narration over cached Azure TTS when `preferNativeAudio` is enabled, supported mixed `{sentence} {sentence-audio}` field templates, and added `{glossary-brief}` and `{book}` parity.

## [2026.12.12.04] - 2026-12-12

### Fixed

- **Pinyin syllable splitting in dictionary popups & exports (Desktop & Android).** Replaced greedy `INITIALS × FINALS` matching with an exact Mandarin syllable table and minimum-penalty segmentation that enforces GB/T 16159 apostrophe / maximal-onset rules—preventing joined readings like `yínánzázhèng` (`疑难杂症`), `kěnéng` (`可能`), `bùnéng` (`不能`), `fǎngǎn` (`反感`), and `dàngāo` (`蛋糕`) from splitting as `yín án zá zhèng`, `kěn éng`, `bùn éng`, `fǎng ǎn`, or `dàng āo` in desktop popups, Anki/CSV exports, and Android tone coloring.
- **Punctuated headword Pinyin coloring (Desktop).** Counted only Han characters when splitting readings and coloring headword characters on desktop (matching Android) and skipped comma separators so multi-clause idioms (e.g. `一言既出，驷马难追`) split and color properly.
- **Dictionary reading merging (Desktop & Android).** Preferred readings with explicit syllable separators (spaces/apostrophes) over unspaced duplicates when merging same-key entries across dictionaries, and matched desktop reading-scoped frequency badges by normalized `reading_key`.

## [2026.12.12.03] - 2026-12-12

### Changed

- **DuChinese catalogue downloads stay in the catalogue (Desktop & Android).** Downloading a DuChinese title on desktop now adds it to the Library in the background—with per-title downloading state, serialized catalogue record updates, and manual-addition sync tombstones—without closing the catalogue or replacing the open book in the Reader. Updated button and status wording from **Import** to **Download** across desktop and Android.

### Fixed

- **Desktop Read Aloud `K` shortcut restarting from the beginning (Desktop).** Fixed `K` (**Play / Pause Read aloud**) to pause and resume active playback in place—matching the popover Play/Pause button—instead of stopping and restarting DuChinese/native or TTS playback from the top of the page.
- **Desktop Reader `Ctrl+F` search toggle (Desktop).** Pressing `Ctrl+F` while the Reader search drawer is open now closes the drawer and restores focus to the Reader.
- **Visual Novel "Speak each line and pause" stopping at card boundaries (Desktop & Android).** Clipped native DuChinese/SMIL narration and TTS playback to the active Visual Novel card so stepping forward speaks only that card instead of continuing through the chapter, stopped playback when toggling the setting or stepping onto non-text slides, removed redundant spoken-sentence highlighting inside VN cards, and unified the setting label to **Speak each line and pause**.
- **Desktop Reading Path action row wrapping (Desktop).** Flattened Reading Path card actions to wrap at the card level with `flex_shrink_0()` so fractional display scaling no longer pushes the last button below the card row height.

## [2026.12.12.02] - 2026-12-12

### Added

- **Save dictionary words without Anki on desktop.** Use the bookmark button in the Reader dictionary popup to save a word and its sentence. Each spelling can be saved once across all books. The first save keeps its original book, chapter and dictionary entries.
- **Export saved words from the book overview.** Choose **Export → Saved words CSV** for the current book or **Master word list CSV** for all local saves. Both include the word, pinyin or reading, sentence, source book, chapter, and separate columns for each dictionary and frequency list.

### Changed

- **Desktop Anki setup.** The popup uses AnkiConnect when you have chosen a deck and mapped at least one field for that language. If you relied on the automatic first deck or default fields, choose a deck and map a field in Settings to keep adding cards. Anki connection errors never trigger a local save. Both new CSV exports include only locally saved words.

## [2026.12.12.01] - 2026-12-12

### Added

- **Automatic startup update check toggle (Desktop).** Added a **Check for updates automatically on launch** switch under **Settings → About & updates** backed by `update.json` (`auto_update`).
- **Quick-add Anki toggle on mobile (Android standard & e-reader).** Exposed the **Quick-add from dictionary popup** preference per language profile in **Settings → Anki**.

### Improved

- **Stable Library analysis cache across unrelated releases (Desktop).** Switched `build.rs` fingerprinting from an exclusion denylist to explicit source allowlists and resolved `Cargo.lock` dependency-closure hashing for `hanstat-analysis` and `hanstat-reading-core`, preventing UI, sync, TTS, catalogue, settings, or unrelated crate updates from invalidating users' existing Library caches.

### Fixed

- **Desktop settings persistence, split-brain & dead-control fixes (Desktop).**
  - Preserved live `tts` configuration when `ReaderPrefs::save()` writes `reader.json` so typography/theme/layout edits no longer overwrite session TTS changes, and eliminated the `YeduApp`/`YeduStore` `plan_settings` split-brain so Reading Path settings apply immediately when marking books read and no longer clobber `left_out` toggles.
  - Wired **System** theme to follow live OS light/dark appearance, implemented **Auto-shuffle mascot design** (on launch and timed intervals) with clamped night hours, honored **Override automatic Chinese/Korean reading speed** (`cpm_by_hand`/`ko_cpm_by_hand`) consistently across Home, Library, Overview, Reader, and exports, removed the dead VSync toggle, and fixed CJK sans-serif font rendering for Quote Card PNG exports.
  - Persisted **Reduced motion**, **Chinese segmenter**, **Settings → Reader → Word-status underlines**, **TTS playback speed pills** (with accurate speed labels and unified `0.5×–2.0×` range), **Toolbar dark/light Reader theme sync**, **Match Traditional ↔ Simplified** reload, **DuChinese** catalogue toggles and custom folder path, and **Qwen3-TTS style prompt** population across language slots.
- **Desktop Reader, Dictionary Popup, TTS, Library & Sync fixes (Desktop).**
  - Fixed `LookupModifier::None` (hover-only lookup) blocking VN click-to-advance, text selection, TTS jump, and child-popup clicks; prevented disabled buttons from firing clicks; fixed `Escape` on nested popups and Reader theme switches to re-render `DictPopupOverlay`; replaced direct `active_lookup = None` resets with `close_all_popups()` so TTS never stays popup-paused.
  - Fixed AnkiConnect **Test connection** to honor custom URL/API key, populated `{frequencies}`, `{frequency-harmonic-rank}`, `{single-frequency-*}`, `{glossary-first}`/`{main-definition}`, collapsed-dictionary glosses, and exact surrounding sentences for Anki cards.
  - Synced TTS language slot when opening Korean books, removed `duchinese.traditional` bleed into non-DuChinese TTS, cleared stale fetched Azure voices on slot switch, fixed split-paragraph & VN TTS sentence highlights, and added TTS auto-follow across Single Page, Two-Page Spread, Continuous Scroll, and Vertical layouts.
  - Fixed Continuous Scroll progress/saved position/`Space`/`PageDown`/`PageUp` scrolling, Vertical dynamic page counts/margins/line-height, `paragraph_spacing` pagination & `page_width` support, VN nav arrows/margins/wheel-up, layout-switch position preservation with even spread alignment, `End of Book` banner in all layouts, `Ctrl+F` `Enter`/`Shift+Enter` search stepping, `T`/`Q` visible-paragraph targeting, modal shortcut guards, and character-only daily goals in the Reader footer/stats popover.
  - Fixed `+ Known` language targeting in Book/Vocab views, Book **Sections → Read** chapter mapping, Library filter cache invalidation/empty-filter drawers/language-switch selection clearing/Korean unit labels/invalid-cell validation, JJWXC rebuild rekeying (history, custom columns, and LastingTales links), catalogue open/import Reader cleanup, Vocabulary Anki auto-load & full known-state filtering, per-book `book_inputs` overrides in Reader, post-data-folder-move font rescanning, and LAN/Dropbox sync fixes (all 9 LAN Settings flags, Korean deletion tombstones, LAN conflict display/preservation, custom theme export, and atomic Dropbox disconnect).
- **Android Reader, Visual Novel, E-Ink, Read Aloud & Stats fixes (Android standard & e-reader).**
  - Fixed Visual Novel bottom-bar navigation/progress, keyboard & E-Ink hardware page-turn keys, Peek `"Read here"`, Bookmarks, and blank-tap chrome toggle; fixed Vertical-RL horizontal swipe direction and eliminated double-inverted Vertical VN E-Ink tap zones.
  - Synced live Read Aloud speed between the Reader sheet, Settings, and ExoPlayer (with unified `0.50×–2.50×` range); fixed E-Ink **Grayscale images** so it can be toggled off on E-Reader builds; fixed E-Ink hardware key swap/disable precedence over default D-Pad shortcuts; wired Custom Reader Theme **UI text**, **Lookup highlight**, and **Search match** swatches; synced `defaultVertical`, Settings → Reader defaults, synced `dailyGoalMinutes` (including `0`/Off), and live `measuredCpmZh`/`measuredCpmKo` refreshes; fixed Traditional Chinese `"System default"` font reset when legacy keys exist.
  - Fixed deferred dictionary fold collapse/re-expand, Saved Passages → Create Anki card chapter/cloze extraction, Peek `"Read here"` multi-hop link clearing & flush, multiple bookmarks per chapter in Continuous Scroll, LAN Sync Review preference persistence, IPA/Korean frequency dictionary filtering in Anki & Popup settings, Mark-as-Read `"Clear"` dates, Activity All-Time race/`goalListening`/`goalForDay`/`speedAudio`/deleted-book gating/TalkBack units/`"Open in Reader"` routing/`CharactersOverTime` language key, Collection `"Finished"`/`"In progress"` `imported.read` accounting, one-shot `updateToInstall` handoff, E-Reader UI guards, mascot cheer exit animation, Book Audio book-ID selection & clickable voice profiles, custom column delete confirmation, and immediate sync notifications.

## [2026.12.12.00] - 2026-12-12

### Added

- **Cross-device DuChinese downloaded-book detection (Desktop & Android, LAN & Dropbox sync).** Parsed `urn:hanstat:duchinese:{course_id}:{sc|tc|simp|trad}` directly from imported EPUB metadata so both Desktop and Android recognize DuChinese stories and articles regardless of which device downloaded them. Desktop's **Catalogues → DuChinese** tab now displays an **In Library** badge, an **Open** button, and a **Hide imported** toggle; Android automatically backfills its catalogue editions (and upgrades audio availability) when synced or imported DuChinese EPUBs arrive.

### Fixed

- **DuChinese native audio missing the first character & sentence split offset (Desktop & Android).** Aligned `.crd` timing with DuChinese's live end-timestamp convention (syllable 0 starts at `0.0`, syllable `k > 0` starts at `syllable_times[k - 1]`) and parsed numeric `pinyin` fields on numbers, percentages, and acronyms as spoken syllable counts instead of single syllables, eliminating both the cut-off first character and the one-character split shift across sentences.
- **Desktop native Read Aloud stutter between sentences (Desktop).** Replaced per-sentence `cpal` stream teardown/recreation with a single continuous audio stream over the chapter PCM for DuChinese and SMIL narration, with atomic Prev/Next sentence seeking, smooth pause/resume fades, live speed changes, Bluetooth reconnect recovery, and clean final-buffer tail draining.
- **Desktop Home `TODAY` card showing `0 chars` for listening-only progress (Desktop).** Updated the headline character count (and startup goal-met check) to use `goal_today.read_chars` when **Count listening toward daily goal** is enabled, matching the minutes ring and daily goal percentage.

## [2026.12.11.09] - 2026-12-11

### Added

- **Import Yomitan dictionary collections on desktop.** In Yomitan, choose **Settings → Backup → Export Dictionary Collection**. In 夜读, choose **Settings → Dictionary → Import collection…** or drop the exported JSON onto the window. The importer adds terms, frequencies, IPA pronunciations, styles and images. It skips dictionaries that match an installed title or update URL, preserving your existing order and settings.
- **Background import with progress and a results summary.** Large collections are parsed in parallel. In a local release build on a Ryzen 9 5900X, a simulated 10.43 GB collection of 33 dictionaries imported in a median of 9.67 seconds across three warm-cache runs.

## [2026.12.11.08] - 2026-12-11

### Added

- **Delete per-book reading stats from Activity / Reading Stats (Desktop & Android, LAN & Dropbox sync).** Added a right-click menu on Desktop (**Library → Stats → Books read in the reader**) and a long-press menu on Android (**Activity → Books read in the reader**) to delete reading stats for any book — including books already removed from the library — propagating a `book_resets` tombstone watermark across LAN and Dropbox sync.
- **Upgraded desktop in-book `Ctrl+F` search drawer & page highlights (Desktop).** Added uncapped off-thread in-book search with Traditional↔Simplified folding, exact UTF-8 match byte ranges, direct jump to the matching page or continuous-scroll paragraph, passive and active match highlights on reader pages, a Return-to-reading-place peek pill, and IME composition awareness when pressing Enter.

### Fixed

- **Reading timer accuracy, idle trimming, and character counting (Desktop & Android).**
  - **Lookup timing & 10-minute default idle timeout:** Kept the Android reading timer running during dictionary lookups (matching desktop), counted word taps/dismissals, selections, paged touches, and continuous scrolling as reading activity on both platforms, and set the default idle timeout to **10 minutes** across Desktop, Android, and sync defaults.
  - **Option A monotonic idle trimming:** Both platforms now track the exact active time ticked since the last interaction and rewind only those idle seconds on timeout (never raw wall-clock time across pauses, menus, or OS sleep/Doze), removing stale DB rows if a session is trimmed down to zero.
  - **Accurate character & Read Aloud accounting:** Stopped counting characters while the timer is paused, idle-paused, or during active Read Aloud; fixed Android backward chapter turns counting the current page as forward, Visual Novel double-counting, configuration-change `ReaderHudState` resets, toolbar-toggle timer restarts, async flush vs. discard races, and split-session deletion across `dayStartHour`; added deduplicated page counting with backward subtraction, end-of-book phantom-count prevention, progressive Continuous Scroll counting, Read Aloud (`listen`/`audio`) tracking, and crash-safe periodic session persistence on Desktop; updated Desktop's Home Today goal ring and live Reader bar/popover to honor **Count listening toward daily goal** and **Count listening toward reading speed**.
- **Book reset watermark pruning for finished-only books (Desktop & Android sync).** Ensured `book_resets` tombstones cover `max_book_timestamp_ms` and properly prune or preserve finished-only book entries during LAN and Dropbox sync.

## [2026.12.11.07] - 2026-12-11

### Performance

- **120 Hz Android reader rendering & hardware layer caching (Android standard & e-reader).** Added hardware `RenderNode` caching in `NativePageView` (6-page LRU with idle next-page pre-recording in paged mode, 8 × 1024 px vertical-band LRU in continuous scroll), separated static text/highlight layers from dynamic selection/lookup/TTS overlays, batched uniform-gap justified CJK/Hangul runs via `paint.letterSpacing`, batched horizontal vocabulary underlines into single `drawLines()` calls per color, hoisted chapter-wide spoiler-filtered spans and `ChapterCharPrefixIndex`, and decoupled page turns, 1 Hz timer ticks, and debounced position saves from `ReaderScreen` / `MainActivity` recomposition.
- **Much faster popup dictionary opens & Rust dictionary engine (Android standard & e-reader, shared Rust core).** Indexed Yomitan CSS style rules by attribute/pseudo-element in `gloss.rs`, switched `GlossBlockCache` to a zero-alloc hash-keyed LRU, deferred V2 sense decompression/parsing past the first screen, pruned Korean lookup probes at sentence punctuation, added zero-alloc Traditional→Simplified single-char folding and BMP `is_han` fast paths, and expanded `ChapterCache` to a 3-slot LRU. On the UI side, isolated `ReaderLookupState` + `ReaderLookupOverlay` with imperative tapped-word highlights (eliminating full `ReaderScreen` recomposition and synchronous SQLite flushes on tap), kept warm `LazyColumn` slots reused in place with positional keys, batched glossary lines with character-capped chunks, cached lookup counts/book word counts/glosses/tone colors in memory, and dispatched lookups on `Dispatchers.Main.immediate`.
- **Smoother Home, Library, Vocabulary, and startup (Android standard & e-reader).** Replaced the 10 Hz mascot idle loop with smart sleep scheduling and cached sprite loading, downsampled EPUB covers via power-of-2 `inSampleSize`, pre-measured activity heatmap labels, cached tab filters/search snapshots, parallelized startup IO, and added Compose stability configuration and an ART Baseline Profile (`androidx.profileinstaller`).

### Fixed

- **Branding test allowlist.** Allowed JJWXC secret-slot identifiers in the branding test suite.

## [2026.12.11.06] - 2026-12-11

### Fixed

- **JJWXC sign-in persistence and VIP chapter downloads (Desktop).** Fixed the GPUI Catalogues → JJWXC modal discarding WebView login cookies and showing only free chapters: the app now automatically detects and persists JJWXC sessions in the OS credential store (including existing WebView2 logins), opens the mobile sign-in page with automatic sign-in detection and sign-out support, displays signed-in status alongside all free, VIP, locked, and already-saved chapters with live progress/cancellation, decrypts purchased VIP chapters via WebView + obfuscation-font decoding, and rebuilds existing JJWXC books in place while preserving reading progress and stats.

## [2026.12.11.05] - 2026-12-11

### Added

- **Cached voice audition previews on selection (Desktop).** Clicking any Local Qwen3-TTS (custom or built-in) or Azure Neural voice in **Settings → Audio** now speaks a fixed short preview sentence for the active language profile and caches the generated audio under `voice-previews/` (`.opus` / `.mp3`) so subsequent clicks play immediately from disk without regenerating, with instant cancellation when switching voices or closing Settings and a live preview status pill.

### Fixed

- **Custom voice card names & descriptions collapsing to `…` (Desktop).** Gave each custom Qwen3-TTS voice card's text column and truncated lines an explicit inner pixel width in **Settings → Audio** so Taffy's initial `MinContent` pass no longer clamps the available width to `0px` and caches a zero-width ellipsis in GPUI.

## [2026.12.11.04] - 2026-12-11

### Added

- **Custom desktop data folder & crash-safe migration (Desktop).** Added **Move folder…** and **Reset to default** controls under **Settings → System → Data folders & caches** so desktop users can relocate books, dictionaries, TTS caches, and AI models to another folder or drive, with automatic handle/SQLite/mmap release, live progress reporting, crash-recovery journaling, stored-path rewriting, and atomic bootstrap pointer switching (`data-dir.json`).
- **One-tap Anki add & long-press card editor in the mobile dictionary popup (Android standard & e-reader).** Short-tapping `+` in the popup dictionary now adds the word to AnkiDroid immediately in the background (with duplicate guard, instant checkmark state, and confirmation Toast), while long-pressing `+` opens the customizable card field editor dialog.

### Fixed

- **AnkiDroid card creation failing on mobile (Android standard & e-reader).** Fixed `AnkiDroidStore.addNoteFields` moving generated cards individually via `/notes/<id>/cards/<ord>` instead of updating `/notes/<id>/cards` (which AnkiDroid's `CardContentProvider` rejects with `UnsupportedOperationException`), sanitized stray `\u001f` field separators, avoided duplicate `.mp3` extensions on attached media, and unified deck/note-type destination resolution across quick-add, duplicate checks, and the card editor.
- **Custom voice card Export button layout (Desktop).** Refined the custom voice row layout and Export button styling in **Settings → Audio** and **Voice Designer**.

## [2026.12.11.03] - 2026-12-11

### Added

- **Adaptive book deletion & cross-device sync tombstones (Desktop & Android, LAN & Dropbox).** When LAN or Dropbox sync is active, deleting a book now opens an adaptive confirmation dialog offering **Delete on all devices** (default, propagates a delete tombstone and removes the book and its synced audio from Dropbox) or **Remove from this device only** (keeps the book on other devices and ignores it locally so it does not auto-re-download until manually re-imported or downloaded from cloud), while keeping the 8-second Undo window on both platforms.
- **Custom `.voice` export, import, and automatic Dropbox sync/backup (Desktop).** Added **Import voices…** and per-voice **Export** buttons in **Settings → Audio** and the **Voice Designer** modal for portable `.voice` bundles, plus automatic Dropbox backup and cross-PC sync under `/voices/<id>.voice` (included under the **Audio** sync category) with deletion tombstones and clean restore on a new PC.
- **One-click desktop update popover & automatic restart.** Added a status-bar version/update pill and popover showing release notes, live download/install progress, **Install & restart**, **Install without restarting**, and **Restart 夜读** actions alongside matching controls in **Settings → About**, backed by cross-platform relaunch support (`open -n` for macOS `.app` bundles and Windows verbatim-path handling).

### Fixed

- **Deleted books, reset stats, deleted bookmarks/notes, and removed custom columns reappearing after sync (Desktop & Android).** Added last-write-wins sync tombstones and reset watermarks across both LAN and Dropbox sync for deleted books (with clean re-import resurrection), per-book reading resets, global reading-stats resets, deleted or edited bookmarks/highlights/notes, and deleted custom library columns or cleared cell values.

## [2026.12.11.02] - 2026-12-11

### Added

- **LastingTales integration on Android (standard & e-reader).** Added full LastingTales support on Android with OAuth 2.1 PKCE sign-in, encrypted Keystore token storage, per-book linking and chapter calibration from Home, Library, Book overview, and Reader, automatic/manual progress posting, journey finishing, edition counts, and media suggestions — synced seamlessly with desktop over LAN and Dropbox.

### Fixed

- **LAN & Dropbox reading-session sync validation (Desktop & Android).** Fixed `"The peer sent an invalid reading session."` errors caused by colliding desktop session IDs (switched GPUI sessions from 1-second timestamps to millisecond + monotonic sequence IDs and added global ID deduplication/repair on export), UTF-8 byte-length overflow on long CJK book titles (truncating to ≤ 512 UTF-8 bytes instead of 250 characters on both desktop and Android), and unclamped or non-finite session counters; improved validation errors to report the exact failing field and distinguish local vs. peer data.
- **Desktop DuChinese toggle consistency.** Turning DuChinese off in Settings now cleanly hides DuChinese-specific UI (catalogue tab, Reading Path filter, and sync labels) and cancels/clears in-flight DuChinese state.

## [2026.12.11.01] - 2026-12-11

### Added

- **Full LAN & Dropbox sync by default (books, DuChinese & TTS audio, LastingTales, stats, and settings).**
  - **DuChinese & TTS book audio sync**: LAN sync now incrementally streams missing DuChinese native chapter audio (`native/<spine>.{mp3,json}`), TTS sentence clips, and voice profiles (`profiles/*.json`) over TLS; Dropbox sync packs and verifies incremental uncompressed audio ZIPs under `/audio/<book_id>/<hash>.zip` (batching live TTS clips until ≥ 20 clips accumulate, 5 minutes of quiet pass, or the reader closes, while uploading DuChinese native chapters and manual syncs immediately, and auto-compacting packs before reaching the 64-pack limit).
  - **Complete Dropbox auto-sync**: Desktop and Android now automatically upload and download missing book files (`/books/`), audio packs, reading positions, shelf metadata, saved notes, reading sessions, vocabulary, lookups, LastingTales links/settings, custom columns, dictionaries, tracker goals, and reader preferences by default, with paginated `list_folder/continue`, ASCII-safe `Dropbox-API-Arg`, 120 s streaming transfers with HTTP 429/503 retries, startup + 3-minute desktop auto-sync, and automatic v1→v2 Android config migration.
  - **All-on sync defaults**: Both LAN and Dropbox sync now default every category to enabled out of the box (except reader theme on e-reader builds) so all devices stay completely in sync unless you explicitly toggle a category off.
- **Chinese UI font setting (Desktop & Android) & Android interface scale (75%–150%).** Added a **Chinese UI font** selector under **Settings → Appearance** for Chinese book titles, covers, chapter headers, and UI rows, plus an **Interface scale** control on Android (`75%–150%`).
- **Native chapter audio switcher in Read Aloud (Desktop & Android).** Read Aloud controls now show and let you switch between built-in chapter narration (DuChinese, Slow Chinese, 두루책방, EPUB Media Overlays) and TTS voices.
- **Tap lookup key again to dismiss desktop dictionary popup.** Pressing and releasing the lookup modifier key (`Shift` by default) while the popup is open over the same word now closes the popup (configurable via `dismiss_on_lookup_key`).
- **Book deletion confirmation dialogs (Desktop & Android).** Added confirmation prompts before deleting books from Home or Library.

### Fixed

- **Zero-data-loss sync hardening.** Replaced Android `CONFLICT_REPLACE` session merging with monotonic `max`/`min` merge so desktop syncs never wipe Android `page_turns` or shrink session totals; unified desktop/Android TTS clip hashing (`\u{1}` separator with transparent legacy fallback); added 32-revision `Place.history` ancestor chains and revision acknowledgment on both LAN and Dropbox to eliminate false position conflicts after offline moves; added per-category LWW timestamps (`updated_at`) for scalar settings; added LWW + unlink tombstones for LastingTales sync; and fixed the desktop Dropbox conflict dialog chapter off-by-one display.
- **macOS 15+ system CJK font resolution.** Probed CoreText family names via `resolve_font` instead of feeding multi-face `.ttc`/`.otc` system collections into GPUI `add_fonts`.

## [2026.12.11.00] - 2026-12-11

### Fixed

- **Desktop credential storage & menu responsiveness polish.** Fixed a minor credential service-name mismatch on desktop and tightened menu state refreshes across Home, Library, and Reader views.

## [2026.12.10.11] - 2026-12-10

### Changed

- **Desktop dictionary popup performance overhaul (12×–20× faster UI rendering, 4.4× faster cold lookups).** Virtualized the popup body with `gpui::list` so off-screen dictionary entries cost zero text shaping or layout, switched the popup body to CJK-native primary fonts (`Microsoft YaHei` / `Malgun Gothic` on Windows, `PingFang SC` / `Apple SD Gothic Neo` on macOS) with startup font pre-resolution to eliminate DirectWrite custom font-fallback overhead, and replaced per-line `gpui::canvas` hitboxes and listeners with prepaint bounds tracking and a single container-level mouse handler (`src/desktop/views/reader.rs`, `src/desktop/icons.rs`, `src/main.rs`).
- **Faster desktop dictionary lookup backend & coalesced sweeps.** Capped popup glossary decoding to the top 5 match groups while deferring hidden groups until expanded, eliminated redundant JSON re-serialization in popup lookups, added atomic request coalescing so rapid Shift-hover sweeps skip superseded lookups before locking the engine, and moved nested child popup lookups off the UI thread (`src/dict/lookup.rs`, `src/desktop/dict_popup.rs`, `src/desktop/app.rs`).
- **Improved desktop text input selection & Windows Credential Manager storage.** Upgraded desktop `TextInput` cursor placement and click/drag selection to use exact `ShapedLine` metrics with CJK-aware grapheme/word boundaries (`src/desktop/text_input.rs`), and migrated Windows secret storage to Windows Credential Manager with automatic legacy DPAPI migration (`src/secret.rs`).

### Fixed

- **Per-frame vocabulary scan stalls in the desktop dictionary popup.** Resolved `word_known_state` in O(1) against `reader_knowledge_*` instead of running `Known::knows()` linear scans across all known/read-book words on every render frame for non-Anki words, and made `Known::knows()` zero-allocation (`src/desktop/app.rs`, `src/known.rs`).
- **First-hover ~90 ms UI stall on Chinese books.** Fixed `prewarm_reader_jieba()` to also warm lazy idiom/known-word tables via `cut_many` off-thread at startup and made `segmented_word_len_at()` non-blocking while startup prewarm finishes (`src/desktop/reader_state.rs`).

## [2026.12.10.10] - 2026-12-10

### Added

- **Desktop manually marked vocabulary export (`.csv` and `.txt`).** Added **Export .csv** (UTF-8 with BOM, re-importable) and **Export .txt** buttons to both the **Manually marked known** and **Marked unknown** sections in **Vocabulary → Manual** (`src/known.rs`, `src/desktop/views/vocab_modal.rs`, `src/desktop/app.rs`).

### Changed

- **Desktop background cover loading during book analysis & import.** Loaded newly extracted or updated book covers off the UI thread during single-book analysis, batch import, and library re-analysis instead of dropping cached covers or decoding synchronously on the UI thread (`src/desktop/app.rs`, `src/desktop/store.rs`).
- **Clearer Android LAN sync dictionary toggle.** Renamed the LAN sync `"Dictionaries"` chip to `"Dictionary order"` so it clearly reflects that sync transfers dictionary priority order rather than dictionary archive files (`LanSyncScreen.kt`).

### Fixed

- **Android Reader panels closing & position resetting during background auto-sync.** Stopped background LAN and Dropbox auto-sync from incrementing `settingsVersion` when no display setting changed, and applied genuine synced layout/theme changes in place instead of unmounting and recreating `OfflineReader` and `ReaderScreen`. Table of Contents and Font settings sheets no longer close automatically after a few seconds, and chapter jumps via ToC no longer snap back to the start of the book (`OfflineLibraryModel.kt`, `MainActivity.kt`, `OfflineReader.kt`, `ReaderScreen.kt`).
- **Android paginated page turns saving one page behind.** Fixed `saveMeasured` so synchronous `turnImmediate()` page turns persist the new page's offset instead of the previous page's `visible.offset`, eliminating the "flip two pages, jump back one" regression and off-by-one resume offsets (`ReaderScreen.kt`).
- **Desktop → Android reading position & progress sync (LAN and Dropbox).** Desktop now computes and saves portable `source` character offsets on every page turn (`Chapter::source_for_counted_offset`, `ChapterView.counted_to_source`), automatically backfills missing `source` offsets for already-saved in-progress desktop books on sync (`src/desktop/sync_backend.rs`, `src/reading_stats.rs`), and restores synced Android `source` offsets accurately when opening a book on desktop (`src/desktop/store.rs`).
- **Android initial-sync `0% known` coverage race.** Deferred book profile analysis for newly LAN-downloaded books until after synced vocabulary is merged, and guarded `ensureBookProfile` and `ensureProfilesAnalyzed` so background analysis jobs started with an older `VocabMatcher` re-summarize against the latest vocabulary instead of overwriting `shelfSummaries` with stale `0%` values (`LanSyncModel.kt`, `OfflineLibraryModel.kt`).

## [2026.12.10.09] - 2026-12-10

### Added

- **Desktop dictionary update checking & one-click updates.** Restored **Check for updates**, **Update all**, and per-dictionary **Update** actions in **Settings → Dictionary** (`src/desktop/views/modals.rs`, `src/desktop/dict_popup.rs`), showing live download/import progress, per-dictionary update status (`Update available`, `Up to date`, or error tooltip), and safely dropping active memory maps during the folder swap on Windows before reloading off the UI thread.

### Fixed

- **Desktop Reader Shift-hover lookup without moving the mouse.** Moved modifier-change lookup handling onto the focused `yedu-root` dispatch path backed by painted `ReaderParagraph`, `VerticalPageElement`, and nested popup-gloss hitboxes, so pressing `Shift` (or `Alt`/`Ctrl`) while stationary over any character immediately opens the dictionary popup instead of waiting for a `MouseMoveEvent`. Also restored root focus on `Escape` and search close so focus never sticks on unmounted text inputs.

## [2026.12.10.08] - 2026-12-10

### Fixed

- **Desktop Home "Recently read" book titles & subtitles collapsing to `…`.** Gave each recent-shelf caption block and truncated line an explicit `card_w` width so Taffy's initial `MinContent` pass no longer clamps the available width to `0px` and caches a zero-width ellipsis in GPUI.
- **Desktop Reading Path `Reading · %` badge alignment.** Moved the `Reading · %` pill out of the upper title line into the vertically centered right-hand badge/action group alongside the difficulty pill and action buttons.

## [2026.12.10.07] - 2026-12-10

### Added

- **Short 3-word danmei LAN pairing codes (alongside QR codes).** Devices without cameras and E-Ink e-readers can now pair with desktop over local Wi-Fi by entering a short 3-word danmei pairing code (e.g. `jade · lotus · shizun` from a 256-word 3–6 letter wordlist) instead of scanning a QR code, while devices with cameras keep **Scan QR code** as the primary option. Desktop displays the 3-word code with a **Copy** button and IP hint alongside the QR code, advertises active pairing windows on `_yedu-pair._tcp.local.` via mDNS so no IP entry is normally needed (with an optional **Enter IP** fallback), and authenticates the short code with **SPEKE PAKE** (RFC 3526 Group 14) bound to the desktop's TLS 1.3 leaf certificate SHA-256 fingerprint (5-attempt cap, 3-minute expiry) before issuing the same persistent TLS pairing grant. Android adds live danmei word autocomplete chips and typo suggestions for fast typing on slow e-ink keyboards.
- **Android print-grade East Asian typography engine.** Added `EastAsianTypography` (matching desktop CLREQ/JLREQ/KLREQ typesetting) with a backward dynamic-programming paragraph composer (`planLines`), full East Asian kinsoku line-breaking (`NO_START`/`NO_END`, unbreakable paired marks `——`/`……`/`──`, and Korean Auto/Syllables/Words modes), font-measured optical punctuation compression and margin alignment, quarter-em CJK–Latin/digit spacing, and full horizontal and vertical (`vertical-rl`) justification.

### Changed

- **Android E-Ink scrolling, Table of Contents & lookup polish.** Replaced inertial fling scrolling on E-Ink builds with discrete page-jump scrolling (`EInkZeroFling`, `einkPageJumpScroll`, `EInkScrollJumpBar`) across reader sheets and lists, added compact TOC rows, and refined E-Ink lookup sheet and popup settings ergonomics.
- **Desktop mascot real-time lip-sync & adaptive animation loop.** Upgraded the desktop mascot to 50 Hz RMS volume-driven mouth animation (`MascotVoice`) with zero-clip audio tail draining, natural idle sway/blink/flute meditation states, and an adaptive animation loop that runs at ~25–30 FPS during speech/hops and idles with zero repaints when static.

### Fixed

- **Desktop repeated in-app updates without restarting.** Gave `.hanstat-old` update backups unique suffixes per install attempt so installing a second update in the same process no longer fails with `ENOTEMPTY` on macOS or Windows, and tracked the installed pending update cleanly in the UI.

## [2026.12.10.06] - 2026-12-10

### Added

- **Android E-Ink (`ereader`) flavor (`yedu-ereader.apk`).** Added a dedicated lightweight `ereader` Gradle flavor (`arm64-v8a` and `armeabi-v7a`, **−41% smaller** minified APK after stripping CameraX, ZXing, and Kiwi) with a strict high-contrast `#FFFFFF`/`#000000` daylight palette (plus optional inverted night mode), zero animations/ripples, monochrome vocabulary and selection highlight patterns (solid, dotted, dashed, double, long-dash underlines, and boxed outlines), grayscale/contrast-normalized covers and illustrations, optional body ink weight boost, **Settings › E-Ink display & controls** (configurable tap zones with vertical-rl mirroring and word-lookup priority, default-on Volume/Page/D-Pad/Boox/Bluetooth hardware page-turn buttons with swap toggle, anti-ghosting full-screen refresh cadence + chapter/illustration triggers + reflection-guarded Onyx/Boox `EpdController` GC/Regal hooks + generic black-to-white flash fallback), paginated list controls (`‹ Prev / Next ›`) in Library, Table of Contents, Saved items, and Dictionary lookup, tighter low-RAM caches (2-chapter LRU, 8 MiB `RGB_565` illustration budget, 64-block glossary cache), pairing-code-first LAN sync, and offline `.hbook` Bluetooth playback.
- **Android Historical Goals, TXT Encoding Override, Daily Dictionary Auto-Check & DuChinese Audio Fill.** Reading goals now record dated history entries (`from_day`) so changing your daily target preserves past goal days on Reading Activity and Home's year heatmap. **Book Analysis › Options** adds a persisted **Text encoding (TXT)** selector synchronized with the reader, **Settings › Dictionaries** adds a **Check for dictionary updates daily** toggle, **DuChinese** adds **Download audio** on already-imported books lacking audio without rebuilding the EPUB, Book Overview displays catalogue source badges (`DuChinese` / `Slow Chinese` / `두루책방`), and custom fields add **Today** (Date) and **Clear** shortcuts.
- **Android Mascot polish, continuous voice sliders & selective chapter TTS pre-generation.** Added animated glowing night fireflies behind the mascot, drag-to-reposition on Home with **Reset Home position**, and a **Mascot in Reader** daily goal-met cheer overlay. Upgraded Chinese and Korean playback speed (`0.50×–2.00×`) and Azure synthesis rate (`-50% to +100%`) to continuous sliders with tappable direct numeric entry pills, and added expandable selective chapter checkboxes (`All` / `None` / `Generate (N)`) in **Library tools › Book audio**.
- **Android Dictionary update checking, Library filters/sort direction, custom column management & `fvar` font weights.** **Settings › Dictionaries** now parses remote `indexUrl`/`downloadUrl` metadata on import, adds **Check for updates** with natural revision comparison, and supports one-tap streaming updates. **Library** adds an ascending/descending sort direction toggle (`↑`/`↓`), collapsible quick **Filters** (Status and Coverage), and **Move up ↑ / Move down ↓ / Rename** for custom columns in **Library tools**. **Reader › Aa › Fonts** extracts upright OpenType `fvar` named weight instances and shows a read-only `(only weight)` indicator for single-weight fonts.
- **Android Book Analysis Overview & Catalogues upgrades.** **Book Analysis › Overview** adds a **Reading time & speed** card (**Read so far** summary plus an interactive reading-speed CPM slider with direct numeric entry), 6-band difficulty explanations with next-milestone word counts, projected coverage when excluding likely/ticked names, a **Composition & structure** card, a **Korean grammar** summary card, and **두루책방** attribution. **Catalogues** now persists filter/option preferences and adds DuChinese **multi-level filter chips** and cached **cover thumbnails**, Slow Chinese bundled **`Sentence sync`** badges and archive/licence links, and 두루책방 publisher links plus on-demand pre-import **Estimate coverage**.
- **Android Pronunciation IPA, native Anki `{sentence-audio}`, day-boundary session splitting & Audiobook export.** Separated IPA pronunciation dictionaries from frequency badges, fixed Korean IPA lookup matching for dictionaries with empty readings (such as KRDICT EN + Korean Pronunciation), displayed `[IPA]` beside headwords, and wired Korean IPA into Anki `{reading}` and `{ipa}`. Added pure-Rust MP3 frame slicing so Anki `{sentence-audio}` extracts directly from cached `.hbook` clips or DuChinese / Slow Chinese / 두루책방 native chapter MP3s before falling back to Azure TTS. Live reading sessions now split cleanly across `day_start_hour`, and **Library tools › Book audio** adds chaptered **Audiobook (.mp3)** export (ID3v2.3 chapters + cover art) alongside synchronized **`.srt`** and **`.vtt`** subtitle exports.
- **Desktop full-width Library table with resizable, persistent columns.** Expanded the desktop Library Books table to full window width (and Reading Path to `1600px`), added drag-to-resize column dividers with per-column bounds persisted across restarts, and added a **Reset widths** action.

### Changed

- **Faster local Android builds.** Enabled Gradle configuration cache, VFS watch, and a fast no-LTO `[profile.android-dev]` Cargo profile for local debug builds while keeping full `--release` ThinLTO and all three ABIs for release, benchmark, and CI builds.

## [2026.12.10.05] - 2026-12-10

### Added

- **Android Dictionary cross-references, starter dictionaries & Audio/TTS polish.** Tapping internal Yomitan glossary cross-reference links now opens nested lookup popups up to 3 levels deep with a `‹ Back` breadcrumb bar and Android Back unwinding. **Settings › Dictionaries** adds one-click installer cards for **CC-CEDICT**, **KRDICT EN**, and **Korean Pronunciation**. **Read Aloud** now encrypts the Azure Speech key with Android Keystore AES-GCM, separates Chinese vs. Korean playback speed and Azure synthesis rate profiles, adds **Prefer DuChinese / EPUB chapter audio**, pauses/resumes around the daily goal cheer, supports **Tap text to jump**, and switches between per-book imported/cached voice profiles.
- **Android Reading Path v2, Analysis rules & Catalogues upgrades.** **Reading Path** persists settings to `plan.json` and adds `Peak` vs. `Total` optimisation, `Fixed(N)` words/book and continuous target coverage (50–100%), future-book lookahead, incidental learning in Study mode, `Keep series in volume order`, per-book exclusions/restore, manual `↑`/`↓` reordering, and direct numeric entry pills. **Settings › Analysis options** adds **Leave out words that occur only once** (`skip_hapax`) and **Default Chinese segmenter** (`Auto (LTP)` / `Jieba`). **DuChinese** removes the 250-item cap and adds Stories/Courses/Articles, Hide imported, and Sort filters; **두루책방** adds Hide imported, multi-select checkboxes, and batch **Download selected (N)**.
- **Android Home, Activity, Mark Read, Per-book overrides & Diagnostics parity.** **Home** adds a combined-language year heatmap and estimated reading time left on the Continue card and Recent covers. **Reading Activity** adds a **Reading speed over time** chart and **Reading vs listening** breakdown. **Mark as read** supports **Don't add words to my vocabulary** (`no_words`), **Edit read mark**, continuous sliders with direct numeric entry, live previews of newly learned and across-books words, and auto-filled reader dates. **Book Analysis** persists per-book language, Chinese segmenter (`Auto | LTP | Jieba`), and excluded-chapter overrides. **Settings** adds **How analysis works**, **System info & crash log**, **Check for updates automatically**, and **Licence & acknowledgements**.
- **Android Series detection, Import conflict prompt, Books Read, PNG cards & JJWXC polish.** Imports now auto-detect series and volume numbers (`series_index_tenths`, plus Volume # editing and one-tap **Auto-detect series & volumes** in Library tools) and show a **Replace / Keep both / Skip** prompt on title conflicts (carrying reading place, stats, read mark, saved passages, custom columns, and overrides on Replace). **Stats › Collection** adds a **Books read** summary section; **Book Analysis › Export…** adds **Book overview card (.png)** alongside an upgraded **Export library PNG** (cover thumbnails, difficulty mix bar, and coverage). **JJWXC** adds a 3-column **Recent in your library** cover-card grid and persists the **Include the author's notes** toggle across new books.
- **Desktop high-resolution Book Analysis Report PNG & interactive coverage curve.** Added a `1600px` pure-Rust Book Analysis Report PNG renderer (`src/desktop/book_report_export.rs`) with cover compositing, comprehension gauge, stacked breakdown bar, milestones, cumulative coverage curve, word-length distribution, and Hangul fallback font, plus an interactive GPU-painted cumulative word coverage curve with 95%/98% threshold markers and hover tooltips in Library and Book views.

### Fixed

- **Desktop Reader chapter title duplication & session speed warmup.** Stopped emitting synthetic `ChapterTitle` headers on continuation spine documents (`page_header: None`) and reported live session reading speed (CPM) after a 15-second warmup.

## [2026.12.10.04] - 2026-12-10

### Added

- **Android Book Analysis, Vocabulary, Exports & Reading Activity parity.** Book Analysis now includes a Difficulty badge, reading-time estimate at your measured or manual speed, **Coverage milestones** (80/90/95/98/99%), proportional **Anki status** bar, **Word-length distribution**, manual **Re-analyse**, uncapped Words & Characters tables (`%`, `cum%`, `U+XXXX`, 7-way word status filters, `+ Name`), and a full **Export…** sheet (`.tsv`, Words/Chars `.csv`, Unknown `.txt`, Full `.json`, `.epub` copy, and Clipboard copy). Vocabulary adds `Marked unknown` filtering & restore, **Clear all manual marks**, `Taken back` filter, `1×+/2×+/3×+/5×+` lookup filters, Levels **Up to N**, multi-file word-list import, and Names batch add / `.txt` export / Remove all. Reading Activity adds **Day** and **All time** periods, **Today**, **Time / Characters** toggle, and **Books read in the reader**.
- **Android Home, Library, Mascot, Storage & What's New parity.** Home now shows up to 8 recent books with relative read age, an **All-time reading** card, and per-book `⋯` menus (**Overview**, **Mark/Unmark read**, **Remove from recents**, **Reset reading data…**, **Delete** with 8-second **Undo**). Library adds multi-file import and multi-select bulk actions. Settings promotes a real **Storage & models** screen with model descriptions, live disk usage, and cache clearing; **Mascot** adds the `1×`–`5×` pixel-crisp size slider, live preview, and vector comic speech bubble; **About & updates** adds an in-app **What's New & Changelog** viewer, **GitHub Releases** button, and automatic upgrade highlights.
- **Android Visual Novel polish, direct numeric `Aa` entry & Dictionary manager.** Visual Novel mode adds **Hide / Art** card toggle over stage illustrations, Gaussian cloud spoiler blur inside VN cards, per-line voice replay in **Backlog**, and an **End of book / Mark as read** banner. Reader **Aa** and **Popup text size** sliders now support tapping value pills to type exact numbers. **Settings › Dictionaries** groups dictionaries by language (**Chinese**, **Korean**, **Japanese**), displays total and per-language disk sizes, adds expandable **Details** attribution metadata, and confirms before removing a dictionary.
- **Desktop bulk book removal with Undo & Book Overview delete button.** Removing one or multiple selected books in **Library** or from **Book Overview** now stages a single 8-second **Undo** action before finalizing deletion.

### Changed

- **Exact position-based reading progress on desktop.** Saved reader places (`LeftAt`, including Continuous Scroll) now store exact `0.0..=1.0` book-position progress and backfill existing or Android/Dropbox-synced places off the UI thread so displayed progress reflects your current reading position rather than cumulative characters read.
- **Android popup dictionary Anki states & target-language Read Aloud filtering.** The Android popup dictionary now shows a non-interactive `Young` / `Mature` badge for Anki-studied words and disables `+` for existing Anki duplicates; Android Read Aloud filters out spoiler translations and non-target-language fragments during playback and pre-generation.
- **Complete desktop interface-scale polish.** Scaled remaining component dimensions, chart margins, popovers, tooltips, and table columns across all desktop views with `ui_scale`, prevented button/pill/tab text wrapping, and preserved scroll positions across nested virtualized lists.

### Fixed

- **Android Reading Activity zero-goal `NaN` crash.** Fixed division by zero when `daily_goal_minutes = 0` (e.g. synced from desktop) and honoured `daily_goal_chars` across Goal days, day summaries, and the Year heatmap.

## [2026.12.10.03] - 2026-12-10

A big thank you to **Fujiwara**, **衣扣**, **✨nebula✨**, **Candi 🍄**, **Mjollna**, **Hydroclopse**, **Naicha**, and **Wolfi** for reporting bugs and helping polish this release!

### Added

- **Per-font body weight selector in Reader `Aa`.** Inspects OpenType `OS/2` and variable-font `fvar` upright named instances for every installed font and exposes only the weights the currently selected body font actually has (showing a read-only `(only weight)` indicator for single-weight fonts), persisted independently per font family across all Reader layouts.
- **Custom Anki collection path in Settings & Vocabulary.** Added a dedicated **Settings › Anki** tab and editable Anki path controls (**Apply**, **Browse…**, **Clear**) in both **Settings › Anki** and **Vocabulary › Anki** so users with portable or non-standard Anki folders can point 夜读 directly at their `collection.anki2`, profile folder, or `Anki2` directory—and use the app smoothly without Anki installed.
- **Direct numeric entry & auto-hide timing controls.** Added direct numeric text inputs to **Reader › Aa** (Text size, Popup text, Line spacing, Margins) and **Settings › Reading path** (Marking a book read: share learned), plus **Hover scan delay** and **Auto-hide delay** timing settings in **Settings › Dictionary**.
- **Model descriptions in Storage & models.** Each downloadable model in **Settings › Storage & models** now explains what it does and when to download it.

### Changed

- **Major desktop performance overhaul across startup, Reader, and popup dictionary.**
  - **Faster startup:** Moved Anki loading, cover thumbnail decoding, CJK font scanning, dictionary engine init, Jieba init, LAN/TTS/bookmarks setup, and mascot row upscaling off the UI thread with persistent disk caches for scanned font metadata and resized cover thumbnails.
  - **Smoother Reader & popup dictionary:** Virtualized Continuous Scroll, TOC, VN Backlog, and Vocabulary modal lists; replaced per-character Vertical mode DOM elements with a custom glyph-cached `VerticalPageElement`; isolated the dictionary popup into its own overlay entity with off-thread cache-miss lookups, exact-length compound probing, lazy collapsed dictionary entries, LRU paragraph/mark caches, lazy per-chapter EPUB DOM building, and debounced async `Ctrl+F` search.
- **Cleaner status bar & About tab.** Replaced the `"GPUI Preview"` status-bar placeholder with the app version (`v2026.12.10.03`), removed the internal UI gallery preview, and updated the About tab wording.
- **Top 100 Most Widespread Unknown Words.** Restored **Library › Statistics › Most widespread unknown words** from 30 back to the top 100 words using a virtualized list.

### Fixed

- **Crashes when importing books or opening file dialogs (including non-standard Anki setups).** Converted all native file/folder pickers from synchronous modal dialogs to async `rfd::AsyncFileDialog` tasks and moved book import parsing off the UI thread so GPUI never hits `RefCell` re-entrancy panics.
- **Native IME input (Pinyin, Hangul, Kana) in `Reader › 🔍` and all text inputs.** Implemented GPUI's `EntityInputHandler` IME bridge on `TextInput` and guarded Reader shortcut interception while an input is focused so OS IME composition works cleanly.
- **Popup dictionary hover bleed-through & auto-hide.** Occluded the Reader search popover so hovering it never triggers underlying dictionary lookups, and wired `auto_hide`, `hide_delay_ms`, and `scan_delay_ms` to dismiss the dictionary popup reliably when the pointer leaves.
- **Popup dictionary Known/Unknown & Add-to-Anki button states.** The popup now shows only the single appropriate Known/Unknown button (or a non-interactive Anki badge for Young/Mature Anki cards) instead of both buttons at once, and properly detects existing Anki cards (including Auto deck/model, live AnkiConnect checks without poisoning failed checks, local Anki collection status, and immediate refresh after adding) to deactivate the Add-to-Anki button for duplicates.
- **AnkiConnect missing note types & decks in Settings.** Removed the 16-item cap in **Settings › Dictionary › Anki Card Setup**, sorted decks and note types alphabetically, and wrapped long lists in a scrollable picker so every deck and note type is selectable.
- **Settings tab scroll reset & Library Columns input width.** Reset vertical scroll position when switching Settings tabs, and widened the **Library › Books › Columns** input so its placeholder text is fully visible.

## [2026.12.10.02] - 2026-12-10

### Added

- **Three style font dropdowns with CJK/Korean-only scanning.** Replaced the Reader **Aa** single font cycler with a **Serif / Sans** body selector and three dropdowns (**Serif**, **Sans-serif**, **Kai**). Fonts are discovered by inspecting OpenType `cmap`/`name` tables across Windows, macOS, and Linux font folders (including `/usr/share/fonts`, `/usr/local/share/fonts`, `~/.local/share/fonts`, `~/.fonts`, and Flatpak host font dirs), listing only Chinese/Korean-capable fonts and loading user-installed fonts on demand.
- **Linux client-side window decorations & resizing.** Added Minimize, Maximize/Restore, and Close caption buttons to both the main toolbar and Reader bar on Linux when running with client-side decorations, along with right-click titlebar window menus, 8-way perimeter resize edges, and clean exit when closing the last window.
- **Mark as read controls in Library & Book overview.** Added labeled **Mark read / Read** toggle buttons in **Library › Books**, **Library › Reading Path**, and the **Book Analysis** header.

### Changed

- **Direct column-header sorting & full-row book hover in Library.** Removed the redundant sort button strip in **Library › Books** in favour of clicking column headers directly (`▲`/`▼`), and made entire book rows show a pointing-hand cursor and open Book details on click (while preserving checkbox, custom-field, **Mark read**, and **Read** controls).
- **Unified scrolling in the Reader `Aa` popover.** Removed the nested scroll area around the theme swatches and matched the popover height to the window viewport so the entire **Aa** menu scrolls as one container.
- **Android LAN Wi-Fi sync & QR pairing improvements.** Improved LAN interface selection, mDNS discovery, and QR code pairing controls in the Sync modal.

### Fixed

- **Windows window close, maximize/restore toggle, resizing, and geometry persistence.** Removed `track_focus` from the full-window root element (which was calling `prevent_default()` and swallowing `WM_NCLBUTTONDOWN` for caption controls, titlebar drag, and resize edges), added Windows caption controls to the Reader bar, and persisted restored normal bounds alongside maximized state across restarts.
- **Interface scale across the entire desktop UI.** Converted hardcoded pixel font sizes and icon/control heights to `rems` / scaled units so changing **Interface scale** scales the whole main frame on Windows, macOS, and Linux.
- **Linux taskbar UTF-8 app title.** Set `app_id` and explicitly called `set_window_title("夜读")` after window creation so X11 sets `_NET_WM_NAME` (`UTF8_STRING`) instead of mojibake Latin-1 `WM_NAME`.
- **Pre-overhaul custom reader themes.** Loaded custom themes before resolving the saved reader theme on startup and hardened custom theme JSON parsing (BOM stripping, per-entry fallback, and `custom-` ID normalisation).
- **Missing Reading Activity statistics restored.** Restored the Daily goal / Goal streak / Goal met tile, Books finished tile, Listening tile, period-aware Reading speed & Longest streak cards, and the full **Books read in the reader** table in **Library › Statistics › Reading activity**.
- **Mascot click-to-speak & drag-and-drop.** Wired pointer up/move directly on the occluded mascot sprite so clicking plays voice lines and opens the speech bubble reliably while dragging repositions the mascot cleanly.
- **Android continuous-scroll text clipping & duplicate playback controls.** Clipped `ReaderViewport` / `NativePageView` drawing strictly to bounds with opaque non-overlay reader bars so text never overlaps top/bottom controls, and hid the redundant top-bar Play icon while live audio controls are shown at the bottom.

## [2026.12.10.01] - 2026-12-10

### Added

- **Home cover hover `…` menu restored.** Hovering any book cover on **Home** (Hero or Recently read shelf) once again shows a clean three-dot action button with **Overview**, **Mark/Unmark as read**, **Remove from recently read**, **Reset reading data…** (with confirmation), and **Delete from Library** (with 8-second status-bar Undo), plus an **Overview** pill on shelf covers.
- **Automatic background Library re-analysis & manual Reanalyse controls.** Restored pre-GPUI analysis/coverage fingerprinting (`InputsDigest`) so stale or unprofiled Library books automatically re-analyse in the background with live status-bar progress and a **Stop** button, alongside **Reanalyse all / Reanalyse (N)** in **Library**, **Re-analyse** and the Chinese segmenter toggle (`Auto | LTP | Jieba`) in **Book Analysis** and **Settings › Analysis**, and multi-file/catalogue background import analysis.

### Changed

- **Blurred spoiler translations in regular sans-serif.** Replaced the bordered `"Click to reveal translation"` boxes in both the regular reader and Visual Novel mode with soft Gaussian-blurred clouds matching each translation's silhouette; clicking toggles crisp regular sans-serif text.
- **Live mascot preview while Settings are open.** The mascot now floats un-dimmed above the Settings modal so you can judge its size slider and drag or click it without closing Settings.

### Fixed

- **macOS Reader TOC and drawer row clipping.** Separated scrollable viewports from flex columns in the Contents drawer (`Chapters`, `Bookmarks`, `Passages`), search results popover, and VN backlog drawer so rows never collapse vertically.
- **Reading progress persistence on exit (including macOS `Cmd+Q`).** Added quit and window-close flushes (`save_reading_position`, `reading_stats::flush`, `saver::flush`), persisted canonical `(spine, char_offset)` on every turn/switch, and automatically restored the exact page or VN slide across all book-opening paths.
- **Reader character counts matching Library.** Chapter and book character totals in the Reader now use counted Han/Hangul characters (`ch_dom.han_len` / `tree::counted`), propagate `uncounted`/`spoiler` flags through nested blocks, and self-heal stored totals on flush.
- **Full book analysis parity & persistence.** Book analysis now imports canonical copies, caches covers, uses LTP/Kiwi/Jieba + optional LLM review, runs name discovery and Aho-Corasick name exclusion in coverage, applies writing-style difficulty offsets consistently, and persists `Profile`, `Positions`, and `history.json`.
- **Reading Path swapped distinct-word counts.** Fixed `vocabulary_counts()` tuple unpacking so the Reading Path header displays `you know <known> of <total> distinct words` instead of swapping the two numbers.
- **Book Analysis Export menu clipping.** Moved the Export dropdown out of the `overflow_hidden` header card so all export actions stay visible above the tabs and dismiss on outside click.
- **Windows Bluetooth disconnect audio error (`RPC_E_CHANGED_MODE`).** Added an enumerated-device fallback in `select_output_device` to work around `cpal#1402`, wired mid-clip stream-loss recovery with automatic resampling onto the new default output device across all sample formats, and cleared stale Read Aloud errors when leaving or switching books.
- **Native DuChinese & Slow Chinese audio + target-language Read Aloud filtering.** Read Aloud now plays DuChinese cached chapter audio (`.mp3` + `.crd` syllable-aligned slicing), Slow Chinese / EPUB 3 Media Overlays (SMIL), and `.hbook` narration without requiring TTS credentials, and skips spoiler translations and English-only text during playback and batch pre-generation.

## [2026.12.10.00] - 2026-12-10

### Added

- **Pixel-crisp mascot size slider.** **Settings › Appearance** now has a discrete `1×`–`5×` mascot size slider (default `2×`) using exact integer pixel-art replication on the physical pixel grid with zero smooth-scaling blur.
- **Full Visual Novel mode parity on desktop.** Restored sentence and quoted-dialogue slicing (`1 | 2 | 3 | Para` and **Keep quoted dialogue**), all VN settings in the reader **Aa** popover (persisted in `reader.json`), click-to-advance on the card and stage backdrop, 2-stage typewriter reveal (`15–120 ch/s`) with advance caret, clickable ghost context lines (`0–2`), stage illustrations (**Centre** / **Bottom**) with **Hide card** (`H`), **Backlog** drawer (`L`) with click-to-jump and per-line voice replay, attached DuChinese blurred spoilers (`T`), scene break ornaments, CG image slides, dialogue accent bar, chapter progress hairline, VN-aware Read Aloud (**Speak each line & wait**, `R` replay, and continuous follow), end-of-book banner, and position preservation when switching layouts.
- **Characters read over time graph restored.** **Library › Statistics › Reading activity** once again shows the full-width cumulative **Characters read over time** curve combining timed sessions and hand-dated marked-read books (`started`/`finished` dates spread evenly), with collision-avoidant `《Book》` callout labels, leader lines, dots at each book's halfway day, the packed bottom **Books** timeline span strip, bidirectional hover highlights, and click-to-open-book.
- **Reading timer settings in the menus.** Added **Start counting reading time** (**When book opens** vs **Manually (P)**), **Pause timer after idle**, **New day starts at**, **Goal met celebration** (glow & sound), **Discard** session, and the `P` shortcut in both **Settings › Reading** and the in-reader **Statistics** popover.

### Changed

- **Redesigned mascot speech bubble.** Replaced the plain rectangular box with a vector comic speech bubble featuring a curved pointer tail seamlessly merged into the rounded outline, soft drop shadow, snug content-fitted width, reader-theme harmonisation, and viewport edge clamping / auto-flipping.

### Fixed

- **Settings cogwheel update badge.** The blue notification dot on the toolbar's Settings cogwheel now appears only when an update is actually available instead of unconditionally, and startup now checks for updates silently when auto-update is enabled.
- **Release notes popup after updating.** Launching a newer version now compares against `update.json`'s `last_version` and automatically opens **What's New** filtered to the releases since your previous version.
- **macOS Reader Back button overlap.** Added the macOS traffic-light left inset to the Reader top bar (and a draggable titlebar spacer) so the **Back** button is no longer hidden behind macOS window controls.
- **Reading Path currently-reading pinning.** The Reading Path planner now loads word positions and saved reading progress, passes real book titles for series detection, pins started books to the top automatically, and displays a **Reading · X%** badge.
- **Reading timer default on book open.** Opening a book now respects the saved `auto_start` preference (staying paused when set to **Manually (P)**) and no longer counts characters while paused.
- **Home Recently read after resetting stats.** **Recently read** now shows only books with active reading stats and refreshes all in-memory book stats immediately after resetting reading statistics.

## [2026.12.09.06] - 2026-12-09

### Changed

- **New native GPUI desktop interface (replaces `eframe`/`egui`).** The Windows, macOS and Linux desktop app is now built from scratch on GPUI with GPU-accelerated rendering, Catppuccin Mocha and Latte themes, custom icons, smooth motion (respecting Reduced Motion), and full drop-in compatibility with all existing 夜读 data files, settings, vocabulary, sync protocols, and reading history.
- **Redesigned Home, Library, Book Analysis, Settings and Vocabulary views.** Includes an animated Home dashboard with daily goal progress ring, streak badge and cover shelf; virtualized Library tables with custom columns, interactive charts and Reading Path planner; Book Analysis with full exports and outside-reader dictionary lookup; and unified split-pane Settings (12 pages) and Vocabulary (9 pages, Chinese & Korean) modals.
- **Rebuilt Reader with CLREQ/JLREQ/KLREQ typography & sub-8 ms popup dictionary.** Features all 17 built-in + custom reader themes, 1-Page, 2-Page Spread, Continuous Scroll, Vertical (`vertical-rl`), and Visual Novel layouts; print-grade kinsoku line breaking, orphan prevention, optical punctuation squeezing, and CJK–Latin spacing; a resizable CSS-styled Yomitan popup dictionary with cascading child popups, book/library occurrence counts, HSK/TOCFL/NIKL badges, custom unlisted-word definitions, and full AnkiConnect template mapping; right-click Hy-MT3 streaming sentence translation; Azure & local Qwen3-TTS Read Aloud with voice designer; floating animated Mascot with voice lines; pure-Rust Quote Card & Report PNG exports; and built-in Catalogues (DuChinese, Slow Chinese, JJWXC, Duru), Android LAN Sync, and Dropbox Cloud Sync.

## [2026.12.09.05] - 2026-12-09

### Added

- **Visual Novel mode, extended EPUB styling, custom themes, fonts and Quote Export parity on Android.** The Android reader now supports:
  - **Extended EPUB CSS & internal links:** block backgrounds, borders and rounded corners, automatic dark-mode colour contrast flipping, underlines, strikethroughs, emphasis dots, superscript/subscript, tate-chu-yoko (`text-combine-upright`), page breaks, and tappable internal `<a href>` links with a back-jump banner.
  - **Continuous layout sliders, 17-colour custom themes & downloadable/user fonts:** continuous font size, line spacing, paragraph spacing (including **Book default**), horizontal/vertical margins and max line width sliders; 17-colour custom theme editor (page, text, muted, accent, vocabulary highlight colours and more); custom user font imports and additional bundled/downloadable CJK fonts.
  - **Visual Novel mode:** sentence-by-sentence or paragraph slides with dialogue grouping, context lines, optional typewriter reveal, scene illustrations, backlog drawer, and tap-to-reveal translation pills.
  - **Quote Export upgrades:** 17-theme palette picker, separate quote and title font selection, and optional author, chapter and date metadata on exported quote cards.

### Fixed

- **DuChinese translation spoilers are now properly blurred on Android.** Unrevealed translation lines in the Android reader now render with the same smooth Gaussian-feathered word-blob blur as the desktop reader (drawing no real text while hidden, and blocking highlights, long-press selection and accessibility text until tapped), instead of faint readable text behind a translucent box.

## [2026.12.09.04] - 2026-12-09

### Added

- **Dropbox Cloud Sync on desktop and Android.** **Settings › System › Dropbox Cloud Sync** (desktop) and **Settings › Sync with Dropbox** (Android) connect to a private Dropbox App Folder via browser OAuth 2.0 PKCE (refresh tokens are stored in Windows DPAPI / macOS Keychain / Linux Secret Service on desktop and Android Keystore AES-GCM on Android). Each device writes its own snapshot under `/devices/` and merges reading positions, sessions, saved passages and notes, shelf metadata, vocabulary, custom library columns, reading goals and portable reader settings even when your PC is off. Book file uploads and downloads under `/books/` are opt-in and SHA-256 verified. Dropbox shares the same device ID, revision history and idempotent stores as LAN sync, so both can stay on together safely.
- **Reader typography, highlights, spoilers, search and Anki audio parity on Android.** The Android reader now adds per-status Anki highlight toggles (Not in Anki, New, Learning, Young, Mature), CLREQ/KLREQ typography controls (punctuation squeeze, CJK–Latin spacing, Korean line-break mode and paragraph indentation), blurred DuChinese translation spoilers (tap to reveal or hide), TOC chapter character counts with **Copy TOC**, in-book **Find** hit and chapter counts with **Keep open** and a **‹ Prev / Next ›** stepping bar, plus Anki `{audio}` / `{sentence-audio}` card audio attachment and **One-tap add** from the dictionary popup.

### Fixed

- **LAN sync conflict resolution for desktop positions and custom columns.** Resolving a reading-position conflict on desktop now clears the conflict cleanly and advances the base revision so the next sync converges across devices; custom library column cells now carry per-cell edit timestamps so newer edits on either desktop or Android win consistently instead of overwriting each other.

## [2026.12.09.03] - 2026-12-09

### Added

- **Persistent LAN sync between desktop and Android.** Pair once with a QR code ("Remember this phone" / "Remember this computer") and both apps keep your reading positions, reading sessions, saved passages and notes, shelf metadata, vocabulary, custom library columns, reading goals and timer settings, and portable reader settings in sync automatically whenever both are open on the same Wi-Fi network — across restarts and IP changes, with no new QR code. Desktop advertises on the local network over mDNS (`_yedu._tcp`) on TCP port `41835` and verifies paired phones with pinned TLS 1.3 and HMAC-SHA256 replay-protected handshakes; Android stores pairing secrets in the Android Keystore and discovers/syncs only while the app is open. Both devices list paired peers with **Forget** (which revokes trust on both sides) and show explicit **Keep phone** / **Use desktop** choices when both devices moved in the same book.
- **Custom popup tone colours and dictionary popup settings on Android.** Settings › **Dictionaries** now matches the desktop's popup dictionary options: separate toggles for colouring pinyin and headword characters by tone, RGB/hex/swatch pickers for tones 1–4 with **Reset to default**, frequency sort dictionary and badge visibility, independent popup theme and text size, and collapsible dictionary sections.
- **Per-language Anki cards and full Yomitan templates on Android.** Vocabulary › **Anki** now keeps separate **Chinese** and **Korean** card setups (with **Copy from Chinese**), supports arbitrary per-field Yomitan templates with a **+ Marker** picker (`{expression-simplified}`, `{expression-traditional}`, `{single-frequency-NAME}`, `{cloze-*}`, and all standard markers), shows a live duplicate badge on the lookup sheet's **+** icon, and adds **Include suspended cards** and FSRS stability maturity rules.
- **Read aloud in reading speed, listening stats, daily character goal and in-reader statistics on Android.** Read aloud now records completed sentence characters and audio length at playback speed (**Include read aloud in reading speed**) alongside separate listening time/characters (**Count listening as reading time**), configurable idle timeout, day-start hour, manual or auto-start timer, daily character goal and best streak on Home, a customizable 11-item reader bottom bar with a daily goal hairline, and an expanded in-reader Statistics sheet.

### Changed

- **Cleaner LAN Sync UI on desktop and Android.** Desktop **Settings › System** now shows a dedicated **Android LAN Sync** panel with listener status, paired phone cards, grouped sync-category toggles and a streamlined pairing dialog. Android's **Sync** screen now opens to a **Paired computers** dashboard with live **On Wi-Fi / Offline** badges, one-tap **Sync now**, an **Auto-sync** switch, collapsible grouped **Sync options**, and a clean QR review screen replacing per-book checkbox walls with summary cards, category chips and a collapsible book file picker.

## [2026.12.09.02] - 2026-12-09

### Added

- **Custom tone colours in the dictionary popup.** Settings (⚙) › **Popup dictionary** › **Tone colours** has a colour picker for each of tones 1–4, used for both the pinyin and the headword when their tone colouring is on. **Reset to default** restores the active popup theme's colours. The neutral tone keeps the usual text colour.

## [2026.12.09.01] - 2026-12-09

### Changed

- **Separate Anki settings for Chinese and Korean.** The **Anki cards** window has a **Chinese** / **Korean** switch, and each language has its own deck, note type, fields, tags and duplicate setting, so Korean words can go to a Korean note type with fields of its own. If you already had a Korean deck set up, the Korean settings start as a copy of the Chinese ones with that deck, so your cards come out as before until you change them. An empty Korean setup has **Copy from Chinese** to start from the Chinese note type and fields. Korean and Chinese can now also share a deck. Clicking **+** on a word whose language isn't set up opens the window on that language.

### Added

- **Read aloud can count toward reading speed.** Settings (⚙) › **Reading speed** has a new option, **Include read aloud in reading speed**; it is also in the reader's Stats › Settings. With it on, each sentence read aloud to its end adds its characters and the length of its audio, at the playback speed you chose, so pauses, the dictionary popup and page timing don't change it, and a sentence cut short by Stop doesn't count. Every speed uses it: your measured speed and the reading times built on it, each book's speed, the reader's line and Stats panel, and Library Stats. Hovering a speed shows reading and read aloud apart. Sentences are kept from now on whether or not the option is on, so turning it on later uses them. Off by default, and separate from **Count listening (read aloud) as reading time**.

## [2026.12.09.00] - 2026-12-09

### Added

- **Early-version notice on Android.** The first time the app starts, including the first start after updating to this version, a screen explains that 夜读 for Android is still early: things might break, change from one update to the next, or not be implemented yet. Tap **Got it** and it doesn't show again.

## [2026.12.08.09] - 2026-12-08

### Fixed

- **Signing in to JJWXC works again on Android.** JJWXC now asks for a captcha on its sign-in page, so signing in failed with "6018:请校验验证码~". After you enter your email and password, JJWXC's page opens with them filled in. Tap the characters it names, in order, and sign-in carries on by itself. If JJWXC then wants a code from your email or phone, you enter it in the app as before.

## [2026.12.08.08] - 2026-12-08

### Added

- **Simplified and Traditional forms on Anki cards.** Two new field markers, `{expression-simplified}` and `{expression-traditional}`, put the word in Simplified or Traditional characters. Where one of your dictionaries names the word's forms, its spelling is used, so 乾 stays 乾 rather than becoming 干. Otherwise the form is converted. Korean words stay as they are. Fields named Simplified or Traditional now get these markers by default.
- **One frequency list's rank on Anki cards.** `{single-frequency-NAME}` puts a single frequency list's rank for the word in a field, for example `{single-frequency-subtlex}`. The **+** menu and the **Markers** list name the marker for each frequency list you have installed. The field stays empty when that list doesn't rank the word.

### Fixed

- **Signing in to JJWXC works again.** JJWXC now asks for a captcha on its sign-in page, so signing in failed with "6018:请校验验证码~". After you enter your email and password, a window shows JJWXC's page with them filled in. Click the characters it names, in order, and sign-in carries on by itself. If JJWXC then wants a code from your email or phone, you enter it in the app as before.
- **JJWXC sign-in on Linux.** On some systems the sign-in page never loaded and sign-in ended with "Couldn’t reach the JJWXC sign-in page". This happened when your language setting isn't installed in the Flatpak runtime. With NVIDIA's own driver, JJWXC's window also stayed blank. Both now work.

## [2026.12.08.07] - 2026-12-08

### Added

- **JJWXC downloads on Linux.** **Add books › JJWXC…** now works in the Linux Flatpak as on Windows and macOS: sign in with your JJWXC email and password, tick a book's chapters, and they download into a formatted EPUB in your Library, VIP chapters you have bought included. If JJWXC asks for an email code or a captcha, a window shows JJWXC's own page. Your sign-in is kept in your keyring. JJWXC keeps one sign-in active at a time, so signing in here can sign out the app on your other devices.

### Changed

- **The Flatpak now uses the GNOME 51 runtime** instead of the plain freedesktop one, because JJWXC's sign-in needs a web view (WebKitGTK), which only GNOME's runtime has. `flatpak update` (or your software centre) installs it once: about 435 MB to download if you don't have it already. If no other app needs the old runtime, `flatpak uninstall --unused` removes it.
- Every book is analysed again once, in the background, after this update. No counts change.

### Fixed

- **Your saved JJWXC sign-in is put back on Windows.** The app keeps its own encrypted copy of your JJWXC sign-in in case the sign-in window loses it. On Windows, restoring that copy never reached JJWXC's pages, so you could be asked to sign in again. It now does.

## [2026.12.08.06] - 2026-12-08

### Added

- **JJWXC author's notes, if you want them.** The JJWXC download window on Android and the desktop has a new **Include the author’s notes** option. Each chapter's 作者有话说 then follows the chapter, set off by a line down its side in smaller, lighter Kai type. Notes never count towards anything: book length, words, characters read, reading time and speed all leave them out. Turning the option on or off for a book you already have rebuilds it with or without the notes, even when there are no new chapters, and your place and stats stay.
- **Restart the current sentence in Read aloud.** A ↺ button next to the back and forward buttons starts the sentence being read again from its beginning, instead of going back to the one before. On the desktop its shortcut is Ctrl+↑ (change it in Settings › Shortcuts); on Android it is also in the Read aloud sheet.

### Changed

- **Split words in JJWXC books are joined again.** Authors put a / (or ｜, \\) between the characters of words JJWXC would block, such as 做/爱; downloads now remove it. Real choices such as 他/她 or 男/女 are left alone. Book titles, summaries and chapter titles are cleaned too.
- **Chapter numbers for every JJWXC chapter.** Chapters whose titles have no number now get one (第一章, 第二章 …) in the contents and on the chapter page. A 楔子, 序章 or 番外 keeps its own name and doesn't take a number, so the chapters after it are numbered from where the story starts.

Books you already downloaded change the next time you add chapters to them or switch the notes option.

## [2026.12.08.05] - 2026-12-08

### Added

- **Download novels from JJWXC on the desktop.** **Add books › JJWXC…** signs you in to JJWXC with your email and password. If JJWXC asks for an email code or a captcha, the window shows it. Then enter a book's ID or link, tick the chapters you want, and they download into a formatted EPUB in your Library, as on Android. VIP chapters you have bought are included. Books you downloaded before are shown as covers; click one to add chapters, and your reading place, reading time and stats move to the new version. Your sign-in stays on this computer, encrypted for your account.
- **Export the EPUB from a book's Overview.** **Export › EPUB file…** saves a copy of the book's EPUB wherever you choose, without its saved audio, so you don't have to look for it in the app's data folder.

### Changed

- Every book is analysed again once, in the background, after this update. No counts change.

### Fixed

- **"Saved" message after exporting.** After a CSV, JSON or EPUB export, the message in the status bar could disappear before it was ever shown if the save dialog stayed open for more than a few seconds.

## [2026.12.08.04] - 2026-12-08

### Fixed

- **"JJWXC signed you out" at the first VIP chapter.** Right after signing in, a download could stop at the first VIP chapter with this message even though you were still signed in, and a restart then went through. The app now waits for the VIP page to load before reading it. Before reporting a sign-out it also asks JJWXC's account page, and retries the chapter if you are still signed in.
- **Volume titles in JJWXC books.** Lines authors put at the top of a chapter, such as ————【第一卷·启】————, now show as one centred line with short dashes, instead of a paragraph that wrapped in the middle of the dashes. A line of only dashes becomes a ※ scene break. Books already downloaded change the next time you add chapters to them.
- **Dashes split across lines on Android.** A 破折号 (——) or 省略号 (……) no longer breaks across two lines in the reader.

## [2026.12.08.03] - 2026-12-08

### Added

- **Download novels from JJWXC on Android.** The 晋 button in the Library's top bar signs you in to JJWXC (email and password, plus the email code JJWXC asks for on a new device). Then enter a book's ID or link, tick the chapters you want (or All), and they are downloaded into a formatted EPUB in your library: cover, title page with tags and 文案, chapter labels in Chinese numerals with each chapter's 内容提要 under the title. VIP chapters you have bought are included. Ticking more chapters later adds them to the same book, and your reading place, reading time and stats move with it. Your sign-in stays on the device.

### Changed

- **Book styling on Android.** The Android reader now follows a book's own CSS as the desktop does: text sizes, bold and italic (including inside a paragraph), faded text (opacity), letter spacing, the space books put around headings and title pages, side margins, and the width and fade of rules. Headings take the size the book gives them, and a plain rule spans the page. Body text keeps your paragraph and line spacing.

### Fixed

- **Blank lines in Android books.** Empty lines that books put between paragraphs (some open every chapter with several) no longer leave gaps; your paragraph spacing stands in for them, as on the desktop.

## [2026.12.08.02] - 2026-12-08

### Changed

- **Traditional and Simplified forms under the headword on the desktop.** As on Android, a word's other form (这般 / 這般) now shows under the headword in the dictionary popup, and the 【…】 lines and form tags at the top of each entry are gone. Anki cards made with + leave them out of the definition too.

### Fixed

- **Homograph numbers shown as a form.** Entries numbered in 现代汉语规范词典 and 现代汉语词典 (乌², 京²) no longer show the number as one of the word's forms.

## [2026.12.08.01] - 2026-12-08

### Changed

- **Dictionary popup on Android.** Known, name and Anki are now icons next to the headword (a check that fills in once you know the word, a person for names, and +), so the counts and "Looked up" fit on one line. That line keeps its space before your first lookup, so nothing moves when "Looked up 1×" appears.
- **The popup moves out of the way.** When the popup would cover the word you tapped, it opens at the top of the screen instead. Swipe its handle or press Back to close it.
- **Traditional and Simplified forms under the headword.** When a word's other form differs (这般 / 這般), it shows right under the headword. The 【…】 lines and form tags at the top of each dictionary entry are gone.

### Fixed

- **Slow dictionary lookups on Android.** Looking up a word with many dictionaries installed took about three times longer than before the styled glossaries came in. Entries further down the popup are now styled when you scroll to them.
- **Tapping inside a long word on Android.** When a phrase the book's segmenter underlines is missing from your dictionaries (英雄豪杰), tapping a word inside it (豪) now looks up that word (豪杰) instead of the whole phrase. Names still open from their first character.
- **Separate underlines for neighbouring words on Android.** Two underlined words side by side now have a small gap between their lines, so they no longer look like one long word.
- **Books analysed again at every start on Android.** Each time the app opened, it analysed your whole library twice before the word counts came back. It now reuses the saved results.

## [2026.12.08.00] - 2026-12-08

### Added

- **Choose which Anki notes count on Android.** **Vocabulary → Anki → Words to count** takes several decks (each with its subdecks) and several note types, and for each note type the fields that hold the word. Leave them empty to count every deck and every note type by its sort field.
- **Choose where new Anki cards go on Android.** **New cards** sets the deck, note type and fields for cards made with + in the dictionary popup, separately from the notes that are counted, so you can count a vocabulary deck and save new cards to a subdeck.
- **More vocabulary in LAN sync.** Books marked read (with the words they taught and their reading dates), words taken back, and how often you looked words up now sync between the desktop and Android in both directions. Syncing again never counts anything twice.

### Fixed

- **Anki card statuses on Android.** When no note type had been chosen, Android counted only the first note type in AnkiDroid, so card statuses could come back empty.
- **Book titles on generated covers.** Latin titles no longer break in the middle of a word; they shrink to fit instead.
- **Punctuation spacing on older Android versions.** Two punctuation marks in a row in Chinese text (such as 。」 or ）。) now share their blank space, as on the desktop. Android 15 and later already did this.

## [2026.12.07.18] - 2026-12-07

### Fixed

- **Android reader stuck after a one-page chapter.** In books that start with a one-page cover followed by a one-page title page, the reader could not go past the title page: swiping did nothing and both arrows were greyed out.

## [2026.12.07.17] - 2026-12-07

### Fixed

- **Large system text on Android.** At big font sizes, the bottom navigation, the Vocabulary and Stats tabs and the Home figures shrink to fit instead of breaking words in half ("Vocabu-lary", "character-s") or cutting off letters. The Library book count stays on one line.

## [2026.12.07.16] - 2026-12-07

### Added

- **Choose the reader font on Android.** **Aa → Font** (also in **Settings → Reader**) lists every font on your device that can show Chinese or Korean, each with its name and a sample line set in that font. Pick one for serif and one for sans-serif text, separately for Chinese and Korean books.
- **Download reading fonts.** LXGW WenKai Screen, LXGW WenKai TC, LXGW Neo ZhiSong, LXGW Neo XiHei and jf open huninn for Chinese; Nanum Myeongjo, RIDIBatang, Gowun Batang, Hahmlet, Noto Serif KR and Pretendard for Korean. Each shows a preview before you download it, and downloads are checked before use.
- **Use your own font files.** **Add a font file…** takes a TTF, OTF or TTC font with Chinese or Korean characters. Your fonts are listed first and can be removed again.

## [2026.12.07.15] - 2026-12-07

### Added

- **The desktop's reader themes on Android.** **Aa → Page colours** now offers all 17 desktop themes, from Solarized and Catppuccin to Nord, Gruvbox and Tokyo Night, as swatches grouped into Light and Dark. A theme colours the whole reader, including the toolbars, sheets, status bar icons and word highlights.
- **Import several dictionaries at once on Android.** Select multiple .zip files in **Settings → Dictionaries → Import**. If one fails, the others still import, and the failures are listed by file name.

### Changed

- **Better-looking dictionary entries on Android.** Entries keep their dictionary's layout instead of becoming a flat list of lines: bold headwords, grey secondary text, part-of-speech and level badges, numbered senses, and simplified and traditional forms in coloured boxes. Example lists (용례, 例证) start folded; tap to open them. Dictionaries that bring their own stylesheet (现代汉语规范词典, 现代汉语词典, 國語辭典, 现代汉语大词典, 표준국어대사전 and others) need importing again to pick up their layout.
- **One dictionary entry per reading.** A word with several readings, such as 过 (guō, guò, guo), now shows a separate entry for each instead of repeating the dictionary's name in one entry. Readings that differ only in capitals show once, in lowercase (guō rather than Guō · guō), on desktop too.
- **Korean dictionary layout on desktop.** In KRDICT entries, word-class and level labels are badges, and each sense number sits on the line of its definition.

## [2026.12.07.14] - 2026-12-07

### Added

- **Korean TXT chapters.** 夜读 recognizes headings such as 제1화, 프롤로그, and 외전 in Contents and Book analysis. Existing reading places and bookmarks still point to the same passages.
- **Saved reader themes on Android.** In **Aa → Page colours**, name and save your paper and ink colours, then apply them in any book.
- **Reader defaults in Android Settings.** Set text size, reading mode, typeface, spacing, margins, pronunciation guides and page colours from **Settings → Reader**.
- **Custom goal audio on Android.** In **Settings → Reading goal**, choose an audio file, preview it, or switch back to the built-in cheer.

### Fixed

- **Android startup crash in 2026.12.07.13.** The release build keeps the mascot's artwork and voice lines. Home also opens if a sprite cannot be loaded.
- **CJK wrapping on Android.** Opening and closing punctuation stay with the text when a line or column has room. Wrapping keeps supplementary Han characters intact.
- **Android Home.** Today stays visible with an empty library, recent covers stay compact on wide screens, and the mascot has a voice-line action for screen readers.

## [2026.12.07.13] - 2026-12-07

### Changed

- **Smaller Android downloads.** Each release now has one APK per processor type instead of one APK for all of them: `hanstat-android.apk` for almost every phone (about a third of the old size), `hanstat-android-armeabi-v7a.apk` for 32-bit devices and `hanstat-android-x86_64.apk` for Chromebooks and emulators. **Settings → About & updates** picks the right one. 32-bit x86 is no longer built.

### Fixed

- **DuChinese imports on Android.** Adding a DuChinese book failed with "Invalid DuChinese chapter JSON: invalid type: integer `2`, expected a string", because DuChinese now sends the chapter format version as a number.

## [2026.12.07.12] - 2026-12-07

### Added

- **All the mascots on Android.** **Settings → Mascot** (moved out of Reader) has the desktop's eleven designs to pick from, each in its own voice (Wang Lin also says his own quotes), **Switch at random** with the desktop's slider from "only when the app starts" down to every minute, and the hours of the night look.

## [2026.12.07.11] - 2026-12-07

### Added

- **Length and difficulty chart on Android.** **Stats → Collection** plots each book by length (log scale) and the share of its words you know now, over the difficulty bands, as on desktop; tap a point to open the book.
- **Mascot on Android Home.** The pixel flautist stands in the corner of Home with his night look after dark; tap him for a voice line, and he plays the flute when left alone. Turn him off in **Settings → Reader**.

## [2026.12.07.10] - 2026-12-07

### Added

- **Book strip under the Android characters chart.** A bar per book from its first to its last reading day sits under the dates, as on desktop; tap a bar to open the book.
- **Korean words no dictionary has, on Android.** With the Kiwi model, tapping a Korean word that no dictionary lists under Kiwi's dictionary form shows it first with **Reading** and **Definition** boxes for the Anki card. Names Kiwi splits need adding to your names first.

## [2026.12.07.09] - 2026-12-07

### Added

- **Android Stats tab.** A new **Stats** button next to Vocabulary holds **Reading activity** and **Collection** (moved out of Library tools). Collection now shows the words and characters needed for 80–98% of your books, how widely words are shared between books, the unknown words found in the most books (with **Mark known**), and book lengths coloured by difficulty.
- **Characters read over time on Android.** Reading activity charts your running total of characters with a dot per book; tap a title to open the book. **Mark read** takes optional start and finish dates, and a dated book's characters are spread over those days, as on desktop.
- **Name suggestions on Android.** Book analysis → **Names** runs the desktop's word discovery: likely names that are cut wrongly, best guesses ticked, **Add to names**. Book analysis also gains **From reading** (words this book taught you, with take back) and **Notes**.
- **Popup word counts and lookup history on Android.** The dictionary sheet shows how often a word occurs in this book and your library and how often you've looked it up; **Vocabulary → Looked up** lists them. Both can be turned off in **Settings → Dictionaries**.
- **Words no dictionary has, on Android.** Tapping inside a name or other word no dictionary knows shows the whole word first, with **Reading** and **Definition** boxes that fill the Anki card.
- **Goal-met cheer and rainbow on Android.** Reaching the daily goal while reading plays the desktop's sound and its rainbow glow round the screen; each has a switch in **Settings → Reading goal**.

### Changed

- **Android highlights cut words like the Library counts them** (the book's LTP cut, your names and the names its analysis found kept whole). Android shelves are analysed once more after updating.
- **Android layout pass.** Vocabulary's eight sideways tabs are four fixed tabs with page chips; the Library header takes one row; **Book analysis** is a full row on the book page; the reader's top bar has **Find** and **Read aloud**; reader sheets open fully; Pages / Scroll / Vertical is one row.

## [2026.12.07.08] - 2026-12-07

### Fixed

- **Desktop reader stats fit on one row.** The footer uses compact labels for session, chapter, and book stats. On narrow pages, **Stats** opens the full values. The page number or scroll percentage now appears in the header.

## [2026.12.07.07] - 2026-12-07

### Fixed

- **Faster Android dictionary popup.** The reader preloads the sheet in its own window, shows the results immediately, and renders long glossaries as you scroll. On the Pixel 8 Pro, median Korean tap-to-visible time fell from 232 to 48 ms on the first pass and from 231 to 28 ms for cached lookups.

## [2026.12.07.06] - 2026-12-07

### Added

- **Android checks for updates at start.** When GitHub has a newer 夜读 release, the app asks on start-up; **Update** downloads and verifies it and opens the installer, **Later** asks again next start.

## [2026.12.07.05] - 2026-12-07

### Changed

- **Desktop Korean grammar list reads like a textbook**, as on Android: endings show with hyphens (-었-, -다) and lone final consonants as ㄴ, ㄹ, ㅁ.
- **Android year heatmap has month labels**, and Home's **Recent books** no longer repeats the book in the Continue card (and is hidden when there's no other book).

## [2026.12.07.04] - 2026-12-07

### Changed

- **Android Korean grammar list reads like a textbook.** Endings show with hyphens (-었-, -다) and lone final consonants as ㄴ, ㄹ, ㅁ instead of Kiwi's raw jamo; search finds either form.
- **Android Activity layout.** Language and Week / Month / Year sit on separate rows, and the Year view lists months as a compact grid under the heatmap.
- **No sample books in Android releases.** The three built-in example books (and the sample LAN sync) are now only in test builds. An empty library starts with an **Add a book** button.

## [2026.12.07.03] - 2026-12-07

### Added

- **Android Korean analysis with Kiwi, matching the desktop.** Download the Kiwi model (84 MB) in **Settings → Analysis options** or from a Korean book's analysis: Korean books then get the desktop's counts (dictionary-form words, particles and endings as grammar, sentences), with your Korean names as proper nouns. Until then Android approximates as before. Kiwi runs on 64-bit ARM and x86 devices.
- **Android Korean dictionary lookups find the dictionary form.** Tapping an inflected word (떴다, 먹었어요, 추워) looks up its dictionary form (뜨다, 먹다, 춥다) with the desktop's deinflection rules, checks the dictionary's part of speech, and shows the endings it took off. Korean dictionaries imported before this version still work; import them again so verbs and nouns are told apart.
- **Android lookups find words written apart and doubled, and Korean highlights follow Kiwi.** Tapping 说 in 说了梦话 also offers 说梦话, and 高高兴兴 offers 高兴, as on the desktop. With Kiwi loaded, Korean vocabulary highlights mark each word without its particles and endings and judge it by its dictionary form.
- **Android Name button in the lookup sheet.** Mark a word as a name (or take it back) straight from the dictionary popup; analysis and highlights follow.
- **Android Korean grammar list.** A Korean book's analysis has a **Grammar** tab listing the particles, endings and constructions Kiwi found, with counts and national curriculum grammar levels, as on the desktop.
- **Android year heatmap.** **Activity → Year** shows the whole year as small day squares shaded by reading time, with goal days ringed; tap a day to open its week.

### Changed

- **CKIP is removed; LTP segments Chinese in both scripts.** CKIP took minutes per novel. **Auto** now uses LTP for Simplified and Traditional text alike (Traditional is folded to Simplified for the model, as before). Books analysed with CKIP are analysed again with LTP in the background, and the downloaded CKIP model files are deleted.
- **Android word counts now match the desktop.** Book analysis, the shelf columns, Collection and Reading path use the desktop's analysis: the same text extraction, name discovery, idioms, your names and imported word lists, and the same clean-up of the segmenter's output. Download the LTP model (30 MB, checksum-verified) in **Settings → Analysis options** or from a book's analysis; until then Android counts with jieba through the same pipeline. Traditional and Simplified forms of a character count as one when matching across scripts, as on the desktop.

### Fixed

- **Android options no longer hide off-screen.** Tab and filter chips (Book analysis, Library languages, Activity, Vocabulary) wrap onto a second line instead of scrolling sideways. One or two **Recent books** on Home keep the same small cover size instead of stretching across the screen.

## [2026.12.07.02] - 2026-12-07

### Added

- **Android live catalogues (DuChinese, Slow Chinese, and 두루책방).** Browse and import readings directly on Android from **Settings → Catalogues** or **Library tools → Catalogues**: 1,966 DuChinese stories, courses, and articles (with optional device-local email/password or session-cookie sign-in, Traditional Chinese conversion, English sentence translations, and native narration downloads), 204 Slow Chinese podcast transcripts with synced audio overlays, and all 124 SHA-256-verified 두루책방 Korean picture books with embedded narration. Re-importing or updating an edition preserves your reading position.
- **Android native EPUB 3 SMIL and DuChinese chapter narration.** Read aloud now prioritizes embedded EPUB 3 SMIL Media Overlays (두루책방, Slow Chinese, and standard narrated EPUB 3 books) and DuChinese timed chapter MP3s through gapless Media3 playback, with live sentence highlighting, instant intra-chapter seeking, and automatic page and chapter progression.

## [2026.12.07.01] - 2026-12-07

### Added

- **Android desktop-compatible `.hbook` audiobooks and Media3 playback.** Import desktop-generated `.hbook` audio packages (including MP3 and Ogg Opus local-voice clips, with or without the embedded book file) in **Library tools → Book audio**, scan per-voice clip coverage, and export cached audio back to `.hbook` for desktop. Read aloud now runs on imported books through Android Media3 (`ExoPlayer` + foreground `MediaSessionService`) with live sentence highlighting, automatic page/chapter following, audio-focus & Bluetooth disconnect auto-pause, lock-screen/headset controls, variable playback speed (`0.75×`–`2×`), automatic pause during dictionary lookup, and built-in device TTS fallback.
- **Android Azure Neural TTS voices and pre-generation.** Configure your device-local Azure Speech region and key in **Settings → Read-aloud voices**, fetch Chinese and Korean neural voices, stream & cache sentences in the shared desktop `.hbook` cache format with prefetching, or pre-generate whole books offline.

## [2026.12.07.00] - 2026-12-07

### Added

- **Android shelf analysis cache, stat columns, and custom columns.** Imported books are now analyzed in the background into compressed per-book profiles so Library rows, sorting, and Book details show live vocabulary coverage, character counts, unique/unknown word counts, and per-book reading time. Add your own **Text**, **Number**, **Yes / No**, **Rating ★**, and **Date** custom columns in **Library tools**, edit them on any book's detail screen, and search across custom text columns.
- **Android Mark as read & words learned from reading.** Mark any imported book as read from its details screen to record the frequent words it taught you (plus words met across two or more read books), inspect them by source book in **Vocabulary → Learned**, and take back or restore individual words.
- **Android real Collection report and Reading Path.** **Library tools → Collection** now aggregates real Chinese and Korean shelf totals (characters, unique characters, total/unique words, coverage, and top unknown words) and exports real statistics in collection PNGs. **Library tools → Reading path** now plans real imported books in both **Learn while reading** and **Study before each book** modes with ranked study words and UTF-8 `.tsv` study-list export.

## [2026.12.06.07] - 2026-12-06

### Changed

- **Android interface and library management polish.** Remove imported books from the library on the book details screen, toggle sample books in Settings, and sort the Library with a dropdown. Refreshed the Vocabulary tabs, curriculum level selectors, Anki deck/note-type dropdowns, dictionary management cards, reader dictionary popup header, and LAN sync review options.

### Fixed

- **Desktop UI font size slider and category sidebar.** Wait until pointer release completes before rescaling interface fonts so dragging or clicking the UI font size slider never snaps to a different percentage on release. Widen the left-hand category menu in Settings and Vocabulary to fit the active UI font size without awkward line breaks.
- **Korean plural analysis and popup dictionary lookups.** Keep the plural suffix `-들` separate while rejoining derivational noun suffixes (`선생님`, `과학적`, `세계화`), use the Korean scan length in dictionary lookups, and show unlisted Korean lemmas spanning the whole word so they can be marked known, forced as names, or added to Anki.

## [2026.12.06.06] - 2026-12-06

### Added

- **Android vocabulary management, curricula, and AnkiDroid integration.** Manage known words, HSK 3.0 (2025 & 2021), HSK 2.0, TOCFL, and Korean curriculum levels, imported `.txt`/`.tsv`/`.csv` word lists, names and terms, and script/inflection matching rules in the **Vocabulary** tab with persistent storage. Connect directly to **AnkiDroid** to sync New, Learning, Young, and Mature card statuses (using the 21-day maturity rule), check duplicates, and add notes with surrounding sentence context from the reader.
- **Android live reader vocabulary highlighting and enhanced dictionary lookup.** Enable **Vocabulary highlighting** (**Unknown words** or **Anki status**, underlined or highlighted) on imported EPUB and TXT books in both paginated and continuous-scroll modes with OpenCC Traditional↔Simplified matching. The reader's Dictionary sheet now shows tone-colored pinyin, HSK/TOCFL/Korean level badges, a **Mark known** toggle, and a **+ Anki** button on every headword.
- **Android real book analysis and study-list export.** Open **Book → Analysis** on any imported book for parallel Rust-powered **Overview** (characters, unique characters, words, and known-word coverage), **Characters**, **Words** (with level/Anki badges and known toggles), **Sections** (instant include/exclude re-merging), **Names** suggestions, and UTF-8 `.tsv` unknown-word study-list export.
- **Vocabulary LAN sync (desktop and Android).** Sync known-word marks, HSK/TOCFL/Korean curriculum levels, names, and imported word lists between desktop and Android in **Sync with Android**.

## [2026.12.06.05] - 2026-12-06

### Added

- **Continuous scroll mode (desktop and Android).** Choose **Scroll** in desktop **Aa → Reading mode** or **Continuous scroll** in Android **Reading appearance** to stream chapters vertically instead of turning pages (synced via LAN **Reading direction**). Reading position anchors by character/source offset so window resizes, rotation, font changes, and switching between Pages and Continuous scroll stay on the same sentence. Progress and reading stats flush durably on scroll settle, periodic ticks, focus loss, and app backgrounding/pause so closing or crashing never loses your place or session, while net-delta / high-water tracking prevents double-counting when scrolling up and down and prevents scrollbar, TOC, search, or Home/End jumps from inflating character counts.
- **Expanded LAN sync (dictionaries, saved items, and reading sessions).** Sync Yomitan dictionary list and lookup order between desktop and Android (keeping dictionary enablement local by default, with an opt-in checkbox in review), merge per-book saved passages, bookmarks, and notes idempotently, and exchange UUID-keyed reading sessions without duplicating totals on replay.

### Fixed

- **Android dictionary popup and word tap targets.** Pre-resolve fast offline dictionary lookups before opening the sheet and skip partial-expansion snapping so the dictionary popup opens smoothly straight to its final height without jumping down. Fixed the half-glyph leftward shift in tap hit-testing, enlarged horizontal and vertical touch targets with closest-line selection and punctuation snapping, and highlighted the tapped word on the page while the popup is open.

## [2026.12.06.04] - 2026-12-06

### Changed

- **Faster Android Yomitan dictionary imports.** Rebuilt the Android dictionary importer around memory-mapped parallel ZIP decompression, a zero-allocation ARM64 NEON JSON scanner, per-bank glossary deduplication, parallel Zstd-compressed glossary blocks with on-demand structured-content flattening on lookup, and direct file-descriptor imports from Android's document picker without copying large ZIPs to cache. Imports are ~18×–70×+ faster on Pixel 8 Pro (e.g. CC-CEDICT in ~0.4 s, 汉语大词典 in ~1.5 s, and 3.95M-term Wikipedia in ~3.0 s) while keeping full backwards compatibility with previously imported dictionaries and sub-millisecond Rust lookups.

## [2026.12.06.03] - 2026-12-06

### Added

- **Chapter and book read percentages.** Two new bottom bar items, **Chapter read** and **Book read**, show how far through the chapter and book you are at the end of the current page, e.g. `Chapter 66% · Book 58%`. Turn them on separately in **Statistics → Settings → Under the pages** or **Settings → Reader → Bottom bar**. Both are off by default.

## [2026.12.06.02] - 2026-12-06

### Fixed

- **Listening counts as reading everywhere when enabled.** With **Count listening (read aloud) as reading time** on, listened time and pages now appear in Library Statistics and count toward totals, charts, days read, the daily goal and both streaks on Home, in the reader and in the Library. Reading speed still excludes listening.

## [2026.12.06.01] - 2026-12-06

### Added

- **Native Android Canvas reader.** Replaced the WebView reader with an in-process Android Canvas renderer supporting horizontal single-page, wide-screen two-page spreads, vertical-rl CJK columns, horizontal and vertical ruby, mixed-content and full-page raster illustrations, blockquotes, scene-break rules, highlights, swipe/blank-tap controls, and instant page turns (~5 ms median frame time on Pixel 8 Pro, ~13 ms warm book open, and over 100 MiB lower peak memory).
- **Android offline Yomitan dictionaries.** Import Yomitan `.zip` dictionaries (term banks with plain and structured-content glosses, plus frequency and IPA banks) via a pure-Rust memory-mapped Bloom-filter engine with OpenCC Traditional↔Simplified folding. Manage lookup order and enablement in **Settings → Dictionaries**. Single-tap any word in the reader to look it up immediately, or long-tap/drag to open **Yedu tools** (copy, save passage, add note, export quote).
- **Android reading sessions, streaks, and activity.** Track active reading time (with a 90-second idle pause guard) and Han/Hangul character counts per book in SQLite with idempotent UUID session IDs, powering Home’s **Today** card, persisted daily goals, Visual Novel mode on imported books, and **Reading activity** Week/Month/Year charts.
- **Expanded LAN sync.** Share per-book shelf metadata (title, series, index, read state) and separate portable reader settings groups (**Reading direction**, **Typography and spacing**, and **Active reader theme**, with active theme local by default) between desktop and Android.

### Fixed

- **Minified Android native bridge.** Added ProGuard/R8 keep rules for JNA and generated UniFFI bindings so release and benchmark builds open imported EPUB and TXT books reliably.
- **Non-release Android app labels.** Preview and benchmark builds now appear as **夜读 Preview** and **夜读 Bench** alongside the release **夜读** app.

## [2026.12.06.00] - 2026-12-06

### Added

- **Android offline books.** Add EPUB or TXT from the Android file picker. 夜读 keeps a private copy, deduplicates identical files by SHA-256, and remembers each book’s reading place and appearance. EPUB reading supports contents, CJK search, ruby and raster illustration pages. Language and TXT encoding can be set for each book.
- **Android LAN sync preview.** Pair from **Settings → System → Sync with Android** on desktop and **Sync with desktop** on your phone. Both devices review which files, reading positions and per-book reading options to transfer. Pairing uses a short-lived QR code and verifies the desktop’s TLS certificate. Both apps verify file hashes before importing.

## [2026.12.05.08] - 2026-12-05

### Added

- **Android image exports.** Save a collection report as PNG or customize a quote card with vertical text, its own theme and fonts, and optional chapter attribution.
- **Android reader controls.** Assign physical keyboard shortcuts and preview unknown-word and Anki highlights as underlines or coloured backgrounds. The app remembers the appearance and shortcut choices.
- **Android recovery previews.** Exercise interrupted catalogue and model downloads, unavailable voices and translation models, audio package errors, and denied or unavailable AnkiDroid access.

### Changed

- **Android reading and browsing.** Home resumes the most recently opened sample book. Chapter preparation and book search run off the main thread. A 600-book sample shelf is available in Library tools.
- **Shared reading core.** The desktop reader and the opt-in Android development build share Rust EPUB and TXT parsing, CJK search, and chapter positions.

## [2026.12.05.07] - 2026-12-05

### Fixed

- **Characters inside unlisted words.** Holding Shift over a later character of a word missing from every dictionary now looks up that character instead of always showing the whole word. The whole-word entry, with its optional reading and definition for Anki, remains available at the word's first character.

## [2026.12.05.06] - 2026-12-05

### Added

- **Android reader preview.** Horizontal and vertical pagination, two-page spreads on wide screens, pronunciation guides, offline illustrations, and fullscreen controls that slide over the page. The preview includes local bookmarks and private notes, PNG quote cards, Visual Novel cards, and sample read-aloud, translation, and Anki workflows.
- **Android library and settings previews.** Explore sample book analysis, vocabulary, reading paths, activity calendars, catalogues, audio packages, and reader settings. Study lists can be saved as text. The preview uses bundled books and sample services.
- **Selective sync previews.** Android and desktop can review individual books, data categories, and position conflicts. Android also previews per-book Dropbox upload choices, on-demand downloads, and recovery after interruption.

## [2026.12.05.05] - 2026-12-05

### Fixed

- **Dictionary list in Settings.** The horizontal scrollbar no longer covers the last dictionary's controls.

## [2026.12.05.04] - 2026-12-05

### Added

- **Downloaded model management.** Settings → Storage & models lists every downloaded segmentation, local AI and read-aloud model and Korean font with a short description and source link. Delete individual models you no longer need; they are downloaded again only if you use their feature.

## [2026.12.05.03] - 2026-12-05

### Fixed

- **Local read-aloud server on macOS.** Closing 夜读 now stops `tts-server`, including while the model is loading or making audio, instead of leaving it running and holding graphics memory.

## [2026.12.05.02] - 2026-12-05

### Fixed

- **Korean character counts in Visual Novel mode.** The chapter and book counters now count Hangul syllables and update as you advance or go back a slide.

## [2026.12.05.01] - 2026-12-05

### Added

- **Android Stage 0 preview.** Download `hanstat-android.apk` to try the Home screen, library, and reader with sample Chinese and Korean books. The interface follows your system theme using Catppuccin Mocha and Latte. Book import and desktop sync are preview flows driven by sample data. The signed APK includes an in-app GitHub release check under **Settings → About & updates**.

## [2026.12.05.00] - 2026-12-05

### Changed

- **Desktop app maintenance.** Moved Settings, analysis views, and book import into separate modules.

## [2026.12.04.08] - 2026-12-04

### Fixed

- **Window at startup.** The window opens straight at its saved size, or maximised if it was closed maximised, instead of appearing smaller first and then resizing.

## [2026.12.04.07] - 2026-12-04

### Added

- **Paper (dark).** An espresso-brown theme with ivory text and muted brass accents, available under **Aa → Theme** and **Settings → Dictionary → Popup theme**.

## [2026.12.04.06] - 2026-12-04

### Added

- **Slow Chinese (慢速中文).** Use **Add books → Slow Chinese…** to download podcast transcripts and original recordings as offline EPUBs. 夜读 includes sentence timing for 175 episodes. The other 28 episodes with transcripts play as a single track. A transcript-only download is also available.

## [2026.12.04.05] - 2026-12-04

### Fixed

- **Read aloud in DuChinese and 두루책방 books.** Playback uses the book’s recordings and skips passages and chapters without usable audio.
- **Excluded books on the reading path.** The expanded list stays above the status bar. This fix was also listed in the unpublished 2026.12.04.04 build.

## [2026.12.04.04] - 2026-12-04

### Fixed

- **Excluded books on the reading path.** The table now leaves room for the lines below it, so an opened **Excluded books** list no longer goes behind the status bar.

## [2026.12.04.03] - 2026-12-04

### Fixed

- **Overview for Korean books on Home.** Korean books on Home now have the same **Overview** buttons as Chinese books: beside **Continue reading**, on the cover when pointed at, and in the cover's **⋯** menu.

## [2026.12.04.02] - 2026-12-04

### Added

- **Korean book analysis.** Kiwi CoNg analyses Korean EPUB and TXT files locally. The Overview shows Hangul syllables, Hanja, vocabulary by dictionary form, and common particles, endings and constructions. Set a book's language or TXT encoding under **Analysis options**.
- **Separate Chinese and Korean Library views.** The Library remembers the selected language across Books, Reading path and Statistics. Each collection has its own totals, known vocabulary, reading activity and exports.
- **Korean learning tools.** Use NIKL curriculum levels, imported lists, Anki and words learned from reading to measure coverage. The reader highlights Kiwi's word spans, offers the contextual dictionary form, and uses Korean sentence boundaries for read-aloud.
- **Korean prose ratings and translation.** Qwen3.5 rates Korean prose separately. Korean difficulty bands are provisional, and the prose rating is displayed independently of difficulty and the reading path. Hy-MT3 translates Korean reader selections into English.
- **Korean graded books.** Browse 124 두루책방 editions across six levels from **Library → Books → Korean → Graded books…**. Estimate coverage or import the original EPUBs in bulk. Embedded narration plays with the text and stays with the EPUB in a book audio package.

## [2026.12.04.01] - 2026-12-04

### Changed

- **DuChinese is off by default.** Turn it on in **Settings → System → Enable DuChinese** to browse the catalogue, import books and receive chapter updates. Existing EPUBs and downloaded audio remain available offline.

## [2026.12.04.00] - 2026-12-04

### Changed

- **Read aloud by language.** Simplified Chinese, Traditional Chinese, and Korean each remember their engine, voice, synthesis rate, and playback speed. Existing settings carry over automatically. The Azure key and region are shared.

### Fixed

- **Body weight is always visible.** **Aa → Body weight** shows the weight of single-weight fonts and lets you choose a weight for families that offer more than one.
- **Linux user fonts.** The reader scans user font directories and Flatpak’s host font mounts. Fonts with Chinese or Korean glyphs can appear even if their coverage flags are missing.

## [2026.12.03.13] - 2026-12-03

### Added

- **Anki cards for Korean books.** The popup's **+** asks for a Korean deck the first time. Both languages share the note type and field templates. Korean cards use the dictionary's IPA and include the book's sentence and title.
- **Read aloud for Korean books.** Azure has a separate Korean voice setting that defaults to SunHi. Local Qwen3-TTS uses Korean, and the reader handles sentences ending with periods, question marks, and exclamation marks.
- **Korean typesetting.** The Aa menu offers fallback paragraph indents and downloads Gowun Batang, Hahmlet, Noto Serif KR, RIDIBatang, and Pretendard on selection. Korean EPUBs can use CSS emphasis marks.

### Fixed

- **Korean reader layout.** Brackets and middle dots follow Korean spacing rules. Justification limits word-space expansion, and Hangul stays upright in vertical text.
- **Korean popup dictionary.** Lookups recover more irregular forms, including `지으세요` → `짓다`, and can match whole constructions such as `먹었을 거야`. Endings check the headword’s part of speech, and short contractions no longer add unrelated nouns to exact matches such as `시간`.

## [2026.12.03.12] - 2026-12-03

### Added

- **Korean books.** Open or add a Korean EPUB and it goes straight to the Library and the reader. Korean books are read, not analysed: their Library rows show the title, language and reading time but no counts, and the reader has no word marks or known-word buttons. A book is taken as Korean when its `dc:language` says so or, failing that, when most of its text is Hangul.
- **Korean popup dictionary.** Yomitan Korean dictionaries (such as yomitan-ko-dic 2.0.0) work in the popup, including conjugated verbs and adjectives and contracted particles (먹었어요 → 먹다, 난 → 나). The popup shows the IPA and the endings it took off. When you open your first Korean book without a Korean dictionary installed, KRDICT KO-EN and its IPA pronunciations are downloaded, once, as CC-CEDICT is for Chinese. Chinese lookups are unchanged.
- **Korean typography.** Korean pages use Nanum Myeongjo, downloaded with the first Korean book. Justified text breaks between syllables when that spaces the line better, and ragged text breaks at spaces. Choose **Aa → Line breaks** to always use one way. A book's own `word-break` is honoured. Quotes, ellipses and the middle dot stay with their words, and Korean fonts have their own serif and sans slots.
- **Korean reading stats.** Reading time, syllables read and speed are kept apart for Korean books. Home shows a separate Korean row, and the heatmap's hover splits each day's minutes by language. Set a separate Korean reading speed in Settings.

### Changed

- **Font lists.** The font scan now also finds Korean fonts without Chinese glyphs. Each book's font menus list only fonts that cover its language.

## [2026.12.03.11] - 2026-12-03

### Fixed

- **Home button labels.** Text on large buttons such as **Continue reading** now sits slightly lower to line up with the icon.

## [2026.12.03.10] - 2026-12-03

### Added

- **Reader body weight.** Open **Aa → Body weight** to adjust the thickness of normal text. Choose an installed weight or use the slider for variable fonts. The reader remembers your choice for each family. The control appears when the family offers multiple weights.

### Changed

- **More even spacing.** The reader considers line breaks across the paragraph, tightens punctuation and Chinese–Latin spacing where needed, and limits how far characters can spread apart. Paired marks such as …… and —— stay together in horizontal and vertical text.
- **Font weights and italics.** The reader honours numeric EPUB weights and uses real italic faces for Chinese and Latin when available. Chinese characters missing from the italic face fall back to Kai.

### Fixed

- **Text selection and dictionary lookup.** Line breaks and hit areas now use the widths of shaped text, including kerning, ligatures and combining marks.

## [2026.12.03.09] - 2026-12-03

### Changed

- **Home: button labels sit in the middle.** The text on Home's large buttons sat a little low, so the icon beside it looked high. Text and icon are now both centred in the button, and the icons on the mauve buttons (**Continue reading**, **Open book**, **Add books…**) are filled.

### Fixed

- **Settings › Storage & models shows the cache's real size.** Opened before any book, it said 0 saved analyses and 0.0 MB even with a full cache. It now reads the cache whenever the page is shown, and also lists the text taken out of EPUB files for quicker opening, which **Clear analysis cache…** deletes too.

## [2026.12.03.08] - 2026-12-03

### Fixed

- **Reader: chapter lengths in the contents menu match the bottom bar.** The contents menu counted letters and digits as well as Chinese characters, so a chapter's length there could be a few dozen more than the bottom bar's chapter total, and the lengths added up to more than the book's. It now counts Chinese characters only, as the bottom bar and reading stats do. **Copy** copies the same numbers.

## [2026.12.03.07] - 2026-12-03

### Added

- **Reader: punctuation shares room.** Marks side by side, such as 。」 or ：“, now take one and a half characters' room instead of two, as most mainland and Hong Kong books set them. When a closing mark doesn't fit at the end of a line, the line's marks are squeezed to make room for it instead of pushing the character before it down to the next line. Fonts that centre 。，、 (most Traditional fonts) squeeze only brackets. **Squeeze marks side by side** in the Aa panel turns this off.
- **Reader: space around Latin and digits.** A quarter of a character's room now separates Chinese from Latin letters or digits, as in "用 iPhone 拍". It is never added at the start of a line, nor where the book already has a space. **Space around Latin and digits** in the Aa panel turns this off.
- **Reader: a kai font.** Text the book sets in kai (楷) or fangsong (仿宋), often letters, quotations and epigraphs, now shows in a kai font instead of the serif one. Chinese in italics shows upright in kai too, rather than slanted. Choose the font under **Kai** in the Aa panel. By default it is LXGW WenKai (WenKai TC or Kaiti TC for Traditional books when installed).
- **Vertical text: digits side by side.** One or two digits or letters among Chinese, such as 第12章, now sit side by side in one character's space, and so do the short runs a book marks for this. Longer Latin words and numbers are turned on their side, as in printed vertical books, instead of stacked one letter under another.

### Changed

- **Reader: justified Chinese lines.** Justified lines are now spread only between Chinese characters, after spaces and beside pictures, never inside a Latin word or number. Chinese paragraphs the book leaves unjustified are now justified too, by a little, so line ends stay even.
- **Reader: lines line up across facing pages.** After a heading or picture, the text goes back to the same line positions, and the book's larger gaps between paragraphs round to whole lines, so lines on facing pages line up. Gaps you set with **Paragraph spacing** stay exactly as set.
- **Reader: better page breaks.** A paragraph's last line no longer starts a page alone, and its first line no longer ends a page alone: a line moves with it. A heading at the bottom of a page moves to the next page with the text it heads. A paragraph's last line never holds a single character: the character before it moves down too.
- **Reader: tighter headings.** **Line spacing** now applies to text of the reader's size and smaller. Larger headings keep their own, tighter spacing instead of 1.75 times their size.

## [2026.12.03.06] - 2026-12-03

### Fixed

- **Popup dictionary: quicker to show a new word.** With many dictionaries, the popup laid out every visible entry in the frame it opened, which could take 20 ms or more and make the reader stutter. It now lays out entries for at most 4 ms a frame: the first ones show at once and the rest fill in over the next frame or two. With 22 dictionaries, the slowest frames dropped from 24 ms to 14 ms.
- **Popup dictionary: no 16 ms stall on a slow lookup.** On Windows, a lookup that took longer than 3 ms held the reader for a whole system timer tick (about 16 ms). It now waits 3 ms at most.
- **Popup dictionary: first lookups after starting.** The dictionaries' word indexes are now read ahead in the background, at low priority, once the dictionaries load, so the first lookups after starting the app should wait less on the disk.
- **Fewer redraws with the popup open.** While the popup or a reader menu stayed open, the reader redrew the window 20 times a second. It now redraws only when something changes.

## [2026.12.03.05] - 2026-12-03

### Fixed

- **Popup dictionary: auto-hide with popups opened from popups.** With **Auto-hide the popup** on, moving back from a popup to the one it was opened from now closes the newer popup after the delay, and the one under the pointer stays. While the pointer is on the newer popup, the ones it came from stay open.
- **Popup dictionary: a clicked link's popup shows on top.** Clicking a cross-reference in a popup shows its entry above the popup you clicked in, not under it.
- **Popup dictionary: look up a link's text.** Hold the lookup key over a link in a popup to look up its text, like any other text. Clicking a link still opens its entry.

## [2026.12.03.04] - 2026-12-03

### Added

- **Popup dictionary: levels and counts under the headword.** The popup shows the word's level in each graded list you use (the HSK and TOCFL lists you've chosen levels from under Vocabulary, or HSK 3.0 if none), such as **HSK 1** or **TOCFL Novice 2**. Hover a level for the list's full name. Next to the levels it shows how often the word occurs, such as "12× in this book · 1,340× in 25 books", counting Simplified and Traditional forms together. **Show how often the word occurs** in the popup settings turns this off.
- **Popup dictionary: lookup history.** Every popup shown for at least a second counts as a lookup of its first word. From the second lookup, the header says "Looked up N×", in orange from the third time if you don't know the word yet. Hover it for the first and last dates. **Show how often you looked it up** in the popup settings hides this; lookups are still recorded either way.
- **Vocabulary › Looked up.** A new page lists the words you've looked up, with how often, when last, and in which book. You can set the minimum number of lookups, hide known words, search, mark a word known, or forget its lookups.
- **Popup dictionary: tone colours.** The headword's pinyin is coloured by tone in the popup theme's red, orange, green and blue for tones 1–4. **Colour the word by tone** colours the Chinese characters the same way. Each setting works on its own, so you can colour the pinyin, the word, both or neither.
- **Popup dictionary: doubled and A-not-A forms.** Hold Shift over 高高兴兴 or 喜不喜欢, and the popup shows 高兴 or 喜欢 first, with the whole form highlighted on the page.

### Changed

- Every book is analysed again once, in the background, after this update. No counts change.

## [2026.12.03.03] - 2026-12-03

### Fixed

- **Popup dictionary: separable verbs with any measure word.** The two parts of a split word were only found with a few common measure words between them. Now any measure word works after a number or 这/那, or right after 了, so 开了一扇门 shows 开门 and 喝了一大壶酒 shows 喝酒. The list of measure words comes from CC-CEDICT. A measure or size word after a number is never taken as the object, so 开一大片血迹 isn't 开大. 见了一面 is still 见面.
- **Steady Read button.** The mauve buttons (Read on the book's Overview, and Home's main buttons) no longer shrink by 2 px when hovered, and they lighten on hover and press like the other buttons. Read on the book's Overview is the same height as the Export menu next to it.

## [2026.12.03.02] - 2026-12-03

### Added

- **Popup dictionary: separable verbs written apart.** Hold Shift over the verb of a word that other words split, such as 说 in 说了梦话, 帮 in 帮了我一个忙 or 睡 in 睡不着觉, and the popup shows the whole word (说梦话, 帮忙, 睡觉) first, with both of its parts highlighted on the page. ✓ marks the whole word known, and its Anki card has 说了梦话 in bold in the sentence. The 3,694 words come from Wiktionary's Chinese separable verbs and the HSK 3.0 words written with ∥. Only grammar may come between the two parts (了, 个, 一口, 我的, 不, 什么…), and each part must be a word of its own as the book is cut, so 上了车站 isn't 上车. Split words have no name button.
- **Tooltips show your shortcuts.** In the reader (search, page turning, the bottom bar, pausing the timer, Read aloud, Visual Novel mode, the popup's ✓ and name buttons) and in the top bar, a tooltip names the keys you've set for its action, or none if you removed them.

### Changed

- **Clearer wording.** Statistics, tooltips and help explain word counts in plain terms: "total words, counting repeats" instead of "running words", "unique" instead of "distinct", and "Unknown" instead of "Not known" (the Anki filter, words marked unknown). The Total and Unique words tiles explain the difference with an example. Difficulty labels, the reading path's options, the writing-style weight, Vocabulary's marked words and the command line help are reworded too, and Name suggestions has a **How the scores are calculated** section.

## [2026.12.03.01] - 2026-12-03

### Changed

- **Navigation.** Switch between Home, Library, Book and Reader from the top bar. Use **Add books** for local files, DuChinese and book audio packages.
- **Book analysis.** The Book view now has five tabs. Find **Read**, **Export** and **Analysis options** on Overview. In Words, filter for words learned from reading.
- **Vocabulary.** Manage Anki, imported lists, manually marked words, words learned from reading, names and matching rules in one place. The overview shows how much the sources overlap.
- **Settings and Reader.** Settings are grouped by task. Use **Aa** for page appearance and **Read aloud** for voice settings. Settings and Vocabulary switch to a dropdown in narrow windows.
- **Library.** Collection, reading activity and vocabulary statistics are separate views. Less frequent book actions are in the row menu, and advanced reading path options are collapsed by default.

## [2026.12.03.00] - 2026-12-03

### Fixed

- **Popup dictionary: one update-check message.** Clicking **Check for updates** again added another "Every dictionary is up to date." each time, and after an update was installed the old "1 update available." stayed under the new result. The settings now show a single line that follows the dictionaries' state, so it says "up to date" as soon as the update is in.

## [2026.12.02.14] - 2026-12-02

### Added

- **Reader: paragraph spacing (Aa › Paragraph spacing).** The space between paragraphs, from 0 to 2 text heights, in place of what the book asks for, so it can be tighter as well as looser than the book's own. Blank lines that books put between paragraphs (`<p><br/></p>`, as in most JJWXC books) fold into that space rather than adding to it. Headings, table of contents entries and pictures keep the book's spacing. **Reset** goes back to the book's. Not shown in Visual Novel mode.
- **Popup dictionary: scan delay.** With **No key (rest on the word)**, how long the pointer rests on a word before it's looked up, in milliseconds (150 as before; 0 looks it up at once). In the popup dictionary's settings.
- **Popup dictionary: auto-hide.** **Auto-hide the popup** closes the popup when the pointer, with the lookup key held, moves off the text (a margin, a gap between lines) and stays off it for the delay you set, in milliseconds. Moving onto the popup itself doesn't count. Off by default.
- **Reader search: Keep open.** A **Keep open** box in the search sidebar keeps the results open after you go to one, so you can click (or press Enter) through them. It's remembered.

## [2026.12.02.13] - 2026-12-02

### Fixed

- **Reader: the bottom bar's chapter and book items use the room that's free.** With the page number off, the chapter and book part could only take half the page, even with nothing else on the bar, so the chapter's characters were dropped while the book's showed. It now gets the whole width when the page number is off, less the session part on the left when that's shown. With the page number on, it still stops short of it.

## [2026.12.02.12] - 2026-12-02

### Added

- **Reader: characters in the chapter and the book (Aa › Bottom bar).** Two new bottom bar items, each turned on separately: **Chapter chars** and **Book chars** show the Chinese characters through the page (or slide) you're on, out of the chapter's or the book's total, e.g. `Chapter 1,240 / 5,310 · Book 48,900 / 212,400`. They share the right of the bar with time left (`Chapter 1,240 / 5,310, 12 min`). When the bar is too narrow, the book's part shows alone. The book's count appears once every chapter has been built. Both are off by default.

### Changed

- **The toolbar is the title bar (Windows).** The window's own title bar is gone: minimise, maximise/restore and close now sit at the right end of the toolbar, after Import and Export, and of the Reader's menu bar. Drag an empty part of either bar to move the window (Snap and Win+arrow keys work as before), double-click it to maximise or restore, and drag the window's edges or corners to resize it. Win+Z opens Snap layouts and Alt+Space the window menu. macOS and Linux keep the system's title bar.

### Removed

- **Reader: Menu bar: Hide until the pointer is at the top.** The menu bar now holds the window's buttons, so it is always shown.

## [2026.12.02.11] - 2026-12-02

### Added

- **Switch mascots at random (Settings › Mascot › Switch at random).** Shows another mascot, picked at random from all of them, when the app starts and then as often as the slider says: from **Only on app start**, through every 24 to 2 hours in hour steps, down to every 119 to 1 minutes in minute steps. The new mascot hops in; it never switches while one is speaking or being dragged. Picking a mascot by hand gives it a full turn before the next switch.

## [2026.12.02.10] - 2026-12-02

### Added

- **Custom mascot lines (Settings › Mascot › Custom lines).** Write a line of your own (up to 50 characters), choose any of your Azure voices or local voices (designed voices and the built-in speakers), and pick which mascots say it. The line is made once and kept. Mascots with custom lines say one of them on about half their clicks, and their own lines the rest of the time. Each line can be played again, given to other mascots, or deleted.

## [2026.12.02.09] - 2026-12-02

### Added

- **Keep DuChinese imports off the reading path (Settings › Reading path).** Choose what to keep off the path from DuChinese: **Nothing**, **Articles** or **Everything**. The default is Articles: single articles stay off the path, while stories and courses stay on it. Books kept off are not planned, listed as left out or reanalysed for the path. They stay in the Library and its Stats, and can still be opened and marked read.

## [2026.12.02.08] - 2026-12-02

### Added

- **Four white-haired Wang Lin (`仙逆`) mascots with exclusive voice lines (Settings › Mascot).** Choose from four canonical white-haired variants in the sprite picker—Black & Silver Classic (Heaven Defying Bead `天逆珠`), Ascendant White & Gold (Golden Spirit Sword), Demon Spirit Land Crimson-Black (One-Billion Soul Banner `尊魂幡`), and Purple Division Seventh Disciple (Spirit Gourd `仙葫芦`)—each with day and night (`囊萤夜读`) sheets, male voice lines, and five exclusive famous quotes from *Renegade Immortal* voiced by Citrus.

## [2026.12.02.07] - 2026-12-02

### Added

- **Six new ancient Chinese mascots (Settings › Mascot).** Replaces Designs 2 and 3 and expands the roster to seven mascots with matching male and female voice lines, plus day and night (`囊萤夜读`) sprite sheets:
  - **Male**: the original flautist, Cloud-Jade Swordsman (*Jian*), Bamboo-Ink Scholar (folding fan), and Crimson-Gold Vanguard (red-tasseled spear).
  - **Female**: Dunhuang Lotus Harpist (*Konghou*), Moonlight Plum *Guqin* Maiden, and Autumn-Maple Palace Archer (recurve bow).

### Changed

- **Visual mascot picker in Settings.** Settings › Mascot now shows crisp clickable character sprites instead of "Design 1" / "Design 2" text buttons.
- **Smoother Windows vsync with lower latency (Settings › System).** On Windows, the default renderer now uses DirectX 12 with tear-free `Mailbox` presentation and software refresh-rate frame pacing, keeping scrolling responsive, window dragging smooth, and hover animations free of GPU coil whine.

## [2026.12.02.06] - 2026-12-02

### Added

- **Add a word as a name from the popup.** Each popup entry has a new person button, left of ✓. Clicking it adds the word to your names: it is always counted as one word and left out of the difficulty, in every book. The button turns orange once the word is one of your names, and a second click takes it out again. **N** does the same for the first entry (in the reader it is the rebindable shortcut "Popup: add word as a name"). The open book is analysed again, and the reader's pages are cut again straight away, so highlights and the popup's words follow without reopening the book.

### Changed

- **Suggested words is now Names, and explains itself.** The tab says what it's for (names and terms the word counter cuts apart or glues to the next word) and what to do: tick the real names and click **Add as names** (was "Apply N selected"). **Tick best guesses** and **Untick all** replace Select recommended / Select none, the **Wrong** column is now **Cut wrongly**, and the Dependency and Boundary freedom statistics are behind **Show details**. Your own names are listed under the table instead of above it.
- **Forced words are now called your names** everywhere: the toolbar button ("N names"), the **Your names** window, **Add a name**, and the export item.

## [2026.12.02.05] - 2026-12-02

### Added

- **Words from reading tab (Ctrl+7).** A new book tab lists the words that marking books read counts as known: **This book** (its words, most frequent first, with how often each appears in it) or **All books read** (the newest book's first), with the books that took each word and what else makes it known (a + mark, a level or list, Anki). Search them, and **Take back** any you don't really know: they stop counting as known from books read, even when you mark another book read later. **Show taken back** lists them again with an arrow to restore each one.
- **Popup entries for words no dictionary has.** When the book's word under the pointer (a name such as 林黛玉, or a word like 桌肚) isn't in any of your dictionaries, the popup shows it as an entry of its own, marked "Not in your dictionaries", above the shorter words it contains. It has the ✓ and Anki + buttons, and optional **Reading** and **Definition** boxes whose text goes into the card's reading and definition fields. Books cut with CKIP are cut with LTP for this.

### Changed

- **The popup's ✓ can mark a word-list word not known.** A word known from HSK, TOCFL, an imported list or a book marked read now shows a clickable ✓: clicking it marks the word not known everywhere (coverage, highlights, the Library). Only words Anki knows stay locked. Settings › Known words lists them under **Marked not known**, where you can make any count as known again.
- **Copying the table of contents includes each entry's length.** Each line has the entry's length (Chinese characters, letters and digits) after a tab, as the menu shows it, so it pastes into a spreadsheet as two columns.
- **Lower input latency with vsync.** The window now queues one frame instead of two, so clicks and key presses show up a frame sooner.

## [2026.12.02.04] - 2026-12-02

### Changed

- **Vertical sync is on by default (Settings › System).** The window now draws at most one frame per screen refresh. Before, hover animations drew thousands of frames a second, which could make some graphics cards whine on every hover. The new **Vertical sync (vsync)** checkbox turns it off again, which may make dragging the window smoother on Windows. A change applies after a restart, and **Restart now** appears next to it.

### Fixed

- **Settings › System shows with Writing style off.** The version, graphics details, **Copy info** and **Open data folder** were only shown when Writing style was on.

- **Pressing the lookup key again closes the popup dictionary.** Pressing and releasing Shift (or your chosen lookup key) while the popup is open now dismisses it, as intended in 2026.12.02.02. The key's own press was counted as "another key", which kept the popup open.
- **"Mouse wheel turns pages" works with an ordinary mouse wheel.** Each notch now turns one page (or VN slide). Previously a single notch fell short of a page turn, so the wheel seemed to do nothing unless it was spun fast. Smooth-scrolling wheels and touchpads still add up their movement to a page.
- **Choosing a shortcut that starts with Ctrl, Shift or Alt records the whole combination.** Holding Ctrl and then pressing F now records Ctrl+F, instead of being taken as the Ctrl key on its own.

## [2026.12.02.03] - 2026-12-02

### Changed

- **Read aloud follows you into Visual Novel mode.** Switching from Pages to Visual Novel while reading aloud now opens the cards at the sentence being spoken and keeps following it, instead of jumping back to the page's first card.
- **"Speak each line and wait" takes effect mid-reading.** Turning it on while read aloud is playing stops at the end of the current card; turning it off, or going back to Pages, reads on. The sentence being spoken is never restarted.

### Fixed

- **Keyboard shortcuts in Settings are laid out properly again.** Each reader action's keys now sit on one line. Previously they wrapped one key per line, broke inside words ("Backspac/e"), and overlapped or clipped neighbouring rows.

## [2026.12.02.02] - 2026-12-02

### Added

- **Two new mascots & "Night ends at" setting (Settings › Mascot).** Choose between **Design 1** (the original flautist), **Design 2** (a pipa musician with newly recorded female voice lines), and **Design 3** (a new flautist using Design 1's voice lines). You can now set both **Night starts at** and **Night ends at** to control when the mascot switches to reading by fireflies.
- **Custom reader themes.** Create, edit, and delete your own reader colour themes (saved in `custom_themes.json`) and use them for reader pages, the popup dictionary, and quote cards.
- **Customisable reader keyboard shortcuts (Settings › Keyboard shortcuts).** Rebind reader navigation, lookup, and read-aloud shortcuts directly alongside app shortcuts.
- **Reader navigation & bottom-bar controls.** Toggle mouse-wheel page turning and left/right margin clicks, pick which items appear in the reader's bottom bar (page number, session time, characters read, reading speed, chapter/book time left, and daily goal bar), and copy the table of contents as plain text.

### Changed

- **Collapsible Popup dictionary section in Settings (⚙).** The Popup dictionary section now collapses like Keyboard shortcuts so the rest of Settings is quicker to reach.
- **Press lookup key again to close the popup dictionary.** Pressing and releasing the lookup key while the popup is open (without looking up another word or pressing another key) dismisses it.

## [2026.12.02.01] - 2026-12-02

### Added

- **DuChinese native audio for Anki card sentences.** When you opt to download DuChinese audio for a story (or import a portable book with DuChinese audio), creating an Anki card from a page uses the aligned native DuChinese sentence clip for `{sentence-audio}` instead of TTS—even if no Azure or local read-aloud voice is set up. Chapters without downloaded audio, non-spoken headings, and books with **Use DuChinese audio** unchecked fall back to your read-aloud voice as before.

## [2026.12.02.00] - 2026-12-02

### Fixed

- **Popup dictionary definitions no longer turn garbled or blank after font-atlas resets.** Cached popup glossary layouts kept glyph texture coordinates from before egui's font atlas rebuilt (when switching between light and dark themes, opening or closing a book, changing UI text scale or reader fonts, moving between monitors with different DPI, or after long reading sessions when the glyph atlas auto-cleared past 80%). A per-pass font-atlas epoch tracker now invalidates cached popup, reader, and visual novel layouts whenever the atlas resets or overflows, even while the popup is closed.

## [2026.12.01.13] - 2026-12-01

### Added

- **Optional local-AI segmentation review (Settings › Counting).** Turn on *Refine word segmentation with a local AI model* (or pass `--llm-review` to `hanstat-cli`) to use the local Qwen3.5-4B model—shared with Writing style, with no extra download if already cached—in two targeted passes: confirming book-specific proper names, titles, places and organizations (尚藥局, 鈴麗公主, 芙蓉公主, 育奋中学) before segmentation runs, and splitting leftover non-dictionary glued phrases and fragments (皱起眉, 闭上眼, 余光瞥, 分配到, 危害到, 衣帶上) afterwards. Each candidate is judged independently via calibrated token probabilities to avoid batch drift, every split is strictly verified character-for-character (preserving Traditional script losslessly), and results are cached per book.

## [2026.12.01.12] - 2026-12-01

### Fixed

- **Fragments of idioms and longer words no longer pass as rare book names.** A one-off fragment such as 鹅毛大 (next to 鹅毛大雪), 不驯 (桀骜不驯), 幸灾乐 (幸灾乐祸), 物归原 (物归原主) or 心猿 (心猿意马) previously survived because its occurrences inside the longer word inflated its raw-text count. Rare non-dictionary tokens now discount hits inside longer tokens, require at least three standalone hits when emitted only once, split pronoun-prefixed forms (她爸), and always split numeral and directional combinations (十三话, 两万三千, 停顿下来) regardless of cohesion. Every book is analysed again once, in the background, after this update.

## [2026.12.01.11] - 2026-12-01

### Changed

- **Cleaner word segmentation with far fewer fragments and non-word combinations.** The post-segmentation clean-up now checks against curated modern dictionaries (现代汉语规范词典, 现代汉语词典第7版, 國語辭典簡編本 and CC-CEDICT) instead of jieba's uncurated word list, which previously let thousands of fragments (小事化, 不吭, 一刹, 支箭) and ad-hoc combinations slip through. Productive non-dictionary combinations—numbers, dates, clock times and quantifiers (二十三, 一九三一年, 七点, 二楼, 一个), reduplicated adverbs/adjectives with 的/地 (轻轻地, 缓缓地), verb-directional/potential phrases (住下来, 吃下去, 跟不上), noun-locatives (脸上, 桌上, 嘴里), and demonstrative/degree pairs (这种, 很多, 每个)—are split into their parts while normative dictionary words stay whole.
- **Automatic name pre-discovery and tighter book-term checks.** High-confidence character names are discovered on raw text before segmentation runs, preventing split-name cascades (萧驰野 → 萧驰/野眸, 师青玄 → 师青/玄道) in a single pass and carrying over to reader word highlights. Non-dictionary tokens of any frequency are checked for boundary freedom and cohesion so genuine names and worldbuilding terms stay whole while fragments (脊肉, 跳声, 卡刷开) and glued tokens (波利道, 淡淡道) are split. Across ten Simplified and Traditional novels this reduces distinct words by 5–14% (and hapax words by 9–21%) and more than doubles LTP analysis speed by skipping jieba's dictionary load. Every book is analysed again once, in the background, after this update.

## [2026.12.01.10] - 2026-12-01

### Fixed

- **Names no longer count together with the word after them.** The segmenter glues a main character's name to its neighbours so often that some of the results passed for words of the book: 天官赐福 had 谢怜笑 (52), 谢怜心 (77) and 谢怜道 (1,122), and 谢怜 itself was counted 1,800 times too few. A token made of a name that is glued to many different words is now split however often it occurs; terms such as 乌庸人 stay whole. On 64 novels this corrects about 28,000 occurrences and leaves the suggested names as they were. Every book is analysed again once, in the background, after this update.

## [2026.12.01.09] - 2026-12-01

### Changed

- **Redesigned dictionary popup.** Roomier padding, clearer typography and line spacing, a bold headword header with frequency ranks neatly beneath as two-tone pills, matched rounded **✓** and **+** action buttons, and full-width collapsible dictionary bars with subtle left guide rails.

### Fixed

- **Harsh black boxes, white borders and cramped pills in Chinese dictionaries.** Hardcoded `#111` chips and `#454545` borders from Chinese Yomitan dictionaries now harmonise with the active theme's palette on both light and dark themes (soft theme-tinted headword, part-of-speech, sense-number and example pills), with CSS logical margins/padding, `min-width`, and two-colour `color-mix()` supported so badges no longer crowd adjacent text.

## [2026.12.01.08] - 2026-12-01

### Changed

- **Popup dictionary works everywhere.** Hold the lookup key (or rest the pointer with no key) over Chinese text anywhere in 夜读—Home, Library, Overview, Words, Characters, Suggested words, DuChinese, floating windows, and reader panels like Search and Visual Novel Backlog—to look up words, mark them known, or add Anki cards.
- **Popup dictionary settings moved to Settings (⚙).** Dictionary management (import, updates, order, enable/disable, collapsed), lookup key, frequency sort, popup theme (matching the active app/reader theme or a chosen theme), popup size, and Anki card setup now live together under **Settings › Popup dictionary**, accessible both from the status bar cogwheel and from a compact **⚙** button in the reader bar.

## [2026.12.01.07] - 2026-12-01

### Changed

- **No spoken-sentence highlight in visual novel mode.** Because the active card already isolates the current line, read-aloud no longer paints the cyan spoken highlight behind its text in visual novel mode.

### Fixed

- **Scrambled text after switching themes back and forth.** Switching between light and dark reader themes rebuilds the font atlas; cached layouts are now invalidated whenever the font atlas resets (preventing stale glyph coordinates in visual novel mode and across the reader), and visual novel slide caches also account for link, rule and page colours.

## [2026.12.01.06] - 2026-12-01

### Added

- **Visual novel mode in the reader.** Switch to **VN** from the reader bar or **Aa › Reading mode** to read one sentence, dialogue exchange or paragraph at a time inside a centred or bottom-docked card, in both horizontal and vertical (`vertical-rl`) text. Works with every theme, word highlight, popup dictionary, quote export, book search, DuChinese blurred translation (tucked cleanly under the sentence it translates), reading statistics and read-aloud.
- **Ghost context lines, typewriter reveal, Backlog and voiced stepping.** Visual novel mode shows dimmed previous line(s) beside or above the active card (clickable to jump back and hoverable for dictionary lookup), animates text at a configurable speed (default 50 ch/s, or off for instant display; pressing Space/Click mid-reveal completes the line first), keeps chapter illustrations in the stage (**H** hides the card), opens a chapter **Backlog** with **L** (with per-line jump and audio replay), translates or toggles spoilers with **T**, replays voice with **R**, and adds an optional **Voice on step** setting so read-aloud speaks one card at a time and waits for you to advance.

## [2026.12.01.05] - 2026-12-01

### Changed

- **Linux Flatpak repository for automatic updates.** Linux releases are now published to a signed Flatpak repository (`caocaochan/yedu-flatpak`) and installed via `hanstat.flatpakref`, so `flatpak update` and desktop software centres keep 夜读 up to date automatically. If you previously installed the old `.flatpak` bundle, run `flatpak install --reinstall --user https://caocaochan.github.io/yedu-flatpak/hanstat.flatpakref` once to switch over; your data is kept.

## [2026.12.01.04] - 2026-12-01

### Added

- **Graphics fallback and crash reports.** If 夜读 cannot open a window with the default graphics backend, it tries DirectX 12, OpenGL and software rendering automatically (OpenGL and software rendering on Linux; a compatibility mode on macOS). Startup errors and crashes are saved to `crash.log` in the data folder, and Windows shows an error dialog with the details instead of closing silently.
- **System info in Settings.** The bottom of **Settings** shows the version, system, graphics backend, graphics card and driver, with buttons to copy the summary and open the data folder (and the crash log, if there is one).

## [2026.12.01.03] - 2026-12-01

### Added

- **Light and dark mode.** The sun or moon beside the cogwheel switches between them. **Settings › Appearance › Theme** also has System, which follows your system as before and is still the default. The reader keeps its own themes.
- **Night starts at**, in **Settings › Mascot**: when the mascot changes for the night, 18:00 unless you choose another time. The night still ends at 06:00.

## [2026.12.01.02] - 2026-12-01

### Added

- **The mascot by night.** From 18:00 to 06:00 he puts his flute away and reads by a silk bag of fireflies (囊萤夜读), with more of them flying around him. He has five lines he says only then, more often than the others.

## [2026.12.01.01] - 2026-12-01

### Changed

- **Updates will survive a new address.** The GitHub repository is to be renamed from hanstat to yedu. From this version on, updates find it under either name. A version older than this one will have to be updated by hand after the rename.

## [2026.12.01.00] - 2026-12-01

### Changed

- **hanstat is now 夜读** (Yèdú, "night reading"), from 囊萤夜读: reading at night by the light of a bag of fireflies. Only the name is new. Your Library, settings, shortcuts and updates carry on as before, and the program's files are still called hanstat.
- **A new icon.** A firefly whose wings are an open book, lit from below.

## [2026.11.30.10] - 2026-11-30

### Added

- **A new line for the mascot:** 天天就是天天！

## [2026.11.30.09] - 2026-11-30

### Changed

- **A new icon.** A centred 字 in the window's own colours, mauve to lavender on a dark tile; the green bars are gone. It is drawn separately for small sizes, so it stays readable in the taskbar.

## [2026.11.30.08] - 2026-11-30

### Added

- **A mascot.** A small pixel flautist lives in the lower right corner. Click him for one of 20 spoken lines of encouragement in Chinese, and drag him where you like: he stays there between launches. When today's reading goal is met he comes out in the reader, says the goal's message and celebrates. **Settings › Mascot** hides him, puts him back in the corner, or keeps him in the reader all the time; read aloud pauses while he speaks.

## [2026.11.30.07] - 2026-11-30

### Added

- **Known % for everything** in the DuChinese window, off by default. It downloads the first chapter of every story and course, and the whole of each article your account can read, to show how much of each you know. You confirm that you do so **at your own risk**: DuChinese's terms restrict downloading, and it may limit or suspend your account.

### Changed

- **The DuChinese catalogue comes from GitHub.** Hanstat reads one published list of stories, courses and articles instead of walking duchinese.net's 180 pages from every computer. New stories and chapters are added to it within hours. If GitHub can't be reached, **Read it from DuChinese** still does it the old way, slowly. Descriptions are shown only for entries your computer had already fetched.
- **Far fewer downloads for the known percentages.** A first chapter is fetched only for the stories, courses and free articles that stay on screen; a premium article is fetched only with **Work out**. Percentages for texts already downloaded are worked out without fetching. **Best fit for you** ranks what has a percentage, and the rest comes after it.
- **Slower requests in the background.** What you don't wait for, such as percentages and automatic chapter checks, is asked for 2–3 seconds apart. Imports keep their speed.

### Fixed

- **Percentages stop when DuChinese refuses.** Hanstat went on to the next story after a refusal (403) or an expired session. It now stops, says why and offers **Try again**, and it waits as long as DuChinese asks.
- **Stories opened by signing in** could be without a percentage for a week.

## [2026.11.30.06] - 2026-11-30

### Added

- **UI font size.** A slider under **Settings › Appearance** makes the interface's text smaller or larger, from 75% to 150%, with every size in proportion. Icons, covers and pictures keep their size, and rows, columns and windows make room for larger text. Book pages and the dictionary popup keep their own size, under **Aa** in the reader, and exported images don't change.

### Changed

- **Book titles in the Library** are centred in their rows; those without a reading position sat at the top.

## [2026.11.30.05] - 2026-11-30

### Changed

- **DuChinese catalogue discovery resumes after an interruption.** Hanstat saves the series list, the first article page and every tenth page. Reopening the downloader or choosing **Retry** shows the saved entries immediately and continues from the last checkpoint.

## [2026.11.30.04] - 2026-11-30

### Added

- **Standalone DuChinese articles.** Under **Library › Add from DuChinese…**, the **Articles** filter includes readings outside stories and collections. Each imports as a one-chapter EPUB with your selected script, sentence translations and native audio settings.

### Changed

- **One Export… button on the book Overview.** Choose **Audiobook…** to export an audiobook or **Book audio package (.hbook)…** to transfer saved recordings. The package can also include the original EPUB or TXT.

## [2026.11.30.03] - 2026-11-30

### Changed

- **Export audiobook window.** It has a close button (✕) and margins around its text. **20 of 23 selected** beside **Clear** counts the chapters ticked, and the chapter list's scroll bar stays in sight: chapters further down the list could stay ticked unnoticed.

### Fixed

- **Highlighted words at large text sizes.** In many fonts, at wide line spacing or in text larger than its paragraph, the background sat below the characters and cut off their tops, and underlines were out of place. Both now follow the characters themselves. Thank you to **Lotus | 荷园** for reporting this!
- **Exporting an audiobook from the Flatpak.** It failed with “Cannot stage the audiobook … Operation not permitted” where the file was saved through the system's file chooser. The sandbox allows one file per save, so subtitles are asked for in a second save window there.
- **Exporting a saved voice or book audio from the Flatpak.** A name typed without `.voice` or `.hbook` was reported as exported, but left only a hidden file.

Every book is analysed again once, in the background, after this update. No counts change.

## [2026.11.30.02] - 2026-11-30

### Added

- **Highlighted words in the Reader.** **Aa › Highlight words** marks the words you don't know yet, or words by their status in Anki: not in Anki, new, learning, young and mature, each of which you can turn on or off. Choose an underline or a coloured background; the colours come from the reader's theme. Names are left alone, and a word you mark known or add to Anki from the popup changes at once.
- **HSK 3.0 of 2021.** The vocabulary HSK 3.0 was first published with (GF 0025-2021) can be ticked level by level under Known words, alongside or instead of the 2025 lists. The command line has `--hsk2021 N`.
- **Mark a book read without its words.** Untick **Count as known** in the Mark read window to take a book off the reading path without counting any of its words as known.

## [2026.11.30.01] - 2026-11-30

### Changed

- **Lower minimum reading speed.** The reading speed in Settings and on a book’s Overview can now be set as low as 1 character a minute, instead of 50.

## [2026.11.30.00] - 2026-11-30

### Fixed

- **“Cannot read …” after removing a book and updating.** Removing the book that was open left it open, so the restart after an update tried to open its deleted copy, and did so again after every later update. Removing a book now closes it, and a restart no longer opens a book that is gone.
- **Removed books coming back.** A removed book that was still open could return to the Library without its file, for example after marking a word known.

## [2026.11.29.06] - 2026-11-29

### Added

- **Portable book audio.** Choose **Export book audio…** beside **Export audiobook…** on a book’s Overview to save its recordings in a single `.hbook` file. Enable the EPUB/TXT checkbox to include the book. On another instance, choose **Import…** beside **Export** on the main toolbar. Audio-only packages match an existing book by its contents, even if it was renamed. Re-importing fills in missing recordings and keeps existing ones.

## [2026.11.29.05] - 2026-11-29

### Changed

- **Reader translation now uses Hy-MT3-1.8B.** On first use, the reader downloads Tencent's 1.35 GB Q4_K_M model. Translation reserves 2 GiB of VRAM and uses its own RAM and commit thresholds. Writing-style ratings continue to use Qwen3.5-4B. The app loads one model at a time and accounts for the local read-aloud voice when sharing the GPU.
- **Resizable translation popup.** Drag the striped corner to adjust the width and height. Long translations scroll inside the popup, and the reader remembers the size you choose.

## [2026.11.29.04] - 2026-11-29

### Added

- **Local sentence and selection translation in the Reader.** Right-click any sentence (or selected passage) in the Reader and choose **Translate sentence** / **Translate selection** to stream a faithful English translation using the existing local Qwen3.5-4B model (`llama-server`), using up to two preceding sentences as context. Shares a single `llama-server` instance with writing-style ratings (auto-unloading after 60 seconds idle), caches translations for the session, and coordinates VRAM with the local TTS voice so smaller GPUs automatically run translation on the CPU or unload idle GPU models instead of running out of memory.

## [2026.11.29.03] - 2026-11-29

### Fixed

- **Reading path table width and scrollbar clearance.** Restored the Reading path table to fill the full window width while keeping horizontal scrolling on narrow windows, and gave the action buttons enough right-side room so the vertical scrollbar no longer overlaps the remove (`✕`) buttons.

## [2026.11.29.02] - 2026-11-29

### Added

- **Bulk actions in Library Books.** Hover over a row to reveal its checkbox. While books are selected, the Book header offers icon-only Select all, Select none and a menu for marking books read or unread, resetting reading stats and saved positions, recalculating analysis, or removing the selection. Select all follows the current search and filters. One Undo restores the whole removal batch.

## [2026.11.29.01] - 2026-11-29

### Fixed

- **Reading progress for TXT and EPUB.** Saved positions now show as percentages in Reading Path, Library Books, Book Overview, and Library Stats. TXT books now count as started in Reading Path, which estimates the remaining word counts from overall progress.
- **Reading Path controls and totals.** Restore excluded books even when the path is empty. The vocabulary summary counts only books on the path, and the table scrolls horizontally on narrow windows.
- **Reader and Read aloud.** Save and playback errors stay visible. Escape closes one control at a time, in-book search has a toolbar button, and the dictionary pause setting is available for every voice. The quote exporter keeps its save controls visible when the preview and fields scroll.
- **Library and DuChinese.** Search and sort update while the pointer is over the DuChinese list, and failed catalogue loads offer a retry. Library filters respect which columns are available. Vocabulary figures identify when single-occurrence words are excluded.
- **Reading stats and destructive actions.** Sub-minute reading contributes to reading totals, and zero time displays as `0 min`. Bulk deletes and resets require confirmation.

## [2026.11.29.00] - 2026-11-29

Thank you to **Lotus | 荷园** for reporting this!

### Fixed
- **Reading path summary polish.** Fixed singular phrasing when only one book is on the path (`1 book · you know … of its … distinct words` instead of `1 books … their`) and hid the *"Reading the easiest book first, then the next"* comparison whenever there is only one book or the planner's order already matches it, avoiding duplicate numbers.

## [2026.11.28.08] - 2026-11-28

### Changed
- **Updated core dependencies and Linux keyring integration.** Updated the ZIP, compression, hashing, regular-expression and SQLite stacks, including bundled SQLite through `rusqlite` 0.43. On Linux, migrated Secret Service key storage to zbus 6's asynchronous client API while preserving Hanstat's existing synchronous key-storage interface and unlock prompts.

## [2026.11.28.07] - 2026-11-28

### Fixed
- **Robust reading position in the Reader.** Fixed a bug where advancing into a new chapter or jumping via **Contents** (or an internal link without a fragment) kept the previous chapter's character offset instead of resetting to the start, causing subsequent font/theme/layout changes to jump multiple pages forward and causing closing and reopening the book to snap back to the wrong page. Reading position now also stays accurate across one-page/two-page spread toggles, repeated font/size/window reflows, chapters with leading or trailing illustration pages, backward chapter turns, search peeks on exit, and `Home`/`End` jumps, and flushes mid-chapter page turns to disk shortly after turning.

## [2026.11.28.06] - 2026-11-28

Thank you to **✨ nebula ✨** and **Lotus | 荷园** for reporting these bugs and layout issues!

### Fixed
- **All popups and dialogs are scrollable, resizable and stay clear of the taskbar.** Every floating window, modal and dropdown panel across the app and Reader (**Anki cards**, **Dictionaries**, **Settings**, **Anki**, **Known words**, **Forced words**, **Library columns**, **Mark read**, **DuChinese**, **Sign in to DuChinese**, **What's new**, **Export quote**, **Export audiobook**, **Generate locally**, **Design a voice**, **Aa**, **Stats**, **Read aloud**, **Contents**, theme pickers, info popups and confirmation dialogs) can now be resized freely, scrolls both vertically and horizontally when its contents don't fit, and stays constrained within the viewport so it never runs off-screen or behind the taskbar. On Windows, unmaximised startup placement also leaves room for the taskbar.
- **Horizontal scrolling in all book overview tabs.** The book tab bar (**Overview**, **Characters**, **Words**, **Sections**, **Suggested words**, **Notes & method**) and the contents and tables inside all six tabs now scroll horizontally when the window is narrower than their content, and their filter/action bars wrap instead of clipping.

## [2026.11.28.05] - 2026-11-28

### Added
- **DuChinese native audio download and text-synced playback.** The DuChinese window now has an **Audio** option (on by default for new imports) and an **Audio** button on already-imported stories to download DuChinese's native chapter narration alongside each chapter's text. In the Reader, **Read aloud** automatically plays the downloaded DuChinese audio synced to the text using DuChinese's timing data — with sentence highlighting, click-to-jump, playback speed control, pause-on-popup, and automatic page turns, without needing an Azure key or local TTS voice. Chapters without downloaded audio fall back to TTS, and you can switch back to Azure or local TTS anytime via **Use DuChinese audio** in the **Read aloud** panel.

## [2026.11.28.04] - 2026-11-28

### Fixed
- **Read aloud and audiobook export skip DuChinese English translations.** English translation paragraphs in DuChinese stories are now excluded from Read aloud playback, local voice previews and chapter counts, Azure cost estimates, **Play from here**, and audiobook export — regardless of whether they are currently blurred or revealed.

## [2026.11.28.03] - 2026-11-28

### Changed
- **Smoother, faster blur for DuChinese sentence translations.** Replaced the multi-pass text blur with a cached Gaussian-feathered cloud texture drawn per word chunk, removing visual striping artifacts and cutting rendering cost while keeping the same click-to-reveal behaviour across all light and dark themes.

## [2026.11.28.02] - 2026-11-28

### Changed
- **DuChinese sentence translations are blurred until clicked.** In books imported from DuChinese with **Sentence translations** ticked, each English translation paragraph now appears blurred by default in the Reader so it doesn't spoil the Chinese while you read. Click a blurred translation to reveal it (and click it again to re-blur it; dragging across revealed text still selects and copies normally). Works for both newly imported and previously imported DuChinese stories.

## [2026.11.28.01] - 2026-11-28

### Added
- **Horizontal and vertical text direction in the quote PNG exporter.** The **Export quote** dialog now includes a **Text** direction switcher (**Horizontal** / **Vertical**), defaulting to the Reader's current reading direction until overridden and remembered between exports. Vertical mode sets quotes in traditional top-to-bottom, right-to-left columns using the chosen font's vertical punctuation forms (with upright characters and rotated fallback forms matching the Reader), pairing Square and Horizontal cards with a vertical left colophon and Vertical cards with a centered bookmark colophon.

### Changed
- **Balanced, orphan-free line and column wrapping on quote cards.** Both horizontal and vertical quote layouts now use an optimal line/column breaker that honours CJK kinsoku and Latin word boundaries, keeps lines non-increasing in length (no row or column longer than the one before it), and avoids single-character orphans and punctuation right at the start/top of a wrapped line.

## [2026.11.28.00] - 2026-11-28

### Added
- **Choose theme and fonts in the quote PNG exporter.** The **Export quote** dialog now lets you pick a **Theme** independently of the Reader's theme (defaulting to **Same as pages**) and choose separate **Quote** and **Title** fonts from your installed CJK fonts or the bundled LXGW WenKai (defaulting to **Same as reader** and **LXGW WenKai**, with a **Same as quote** option for the title). Your choices are remembered between exports and previewed with the same offscreen renderer used to save the PNG.

### Fixed
- **Opening Export as PNG… no longer corrupts Reader text.** Previously, opening the **Export quote** dialog replaced egui's font definitions on the live window context, wiping the font atlas and scrambling cached page glyphs behind the dialog. The live preview now renders offscreen without touching the Reader's font atlas.

## [2026.11.27.06] - 2026-11-27

### Added
- **Page width and height in the Reader's Aa menu.** The **Aa** panel now includes **Page width** and **Page height** sliders (with **Reset** back to **Auto**). The default **Auto** behaviour is unchanged, adapting automatically to the window, text size and reading direction, while custom widths and heights clamp to the window and work in single-page, two-page spread and vertical modes.
- **Export selected text as a quote PNG.** Right-clicking selected text in the Reader now offers **Export as PNG…**, opening a live-preview dialog styled in the current Reader theme's colours. Choose between **Square** (1024 × 1024 px), **Horizontal** (1024 × 640 px) and **Vertical** (640 × 1024 px) layouts; the card includes the quote, date, book title (automatically read from the book) and author (read from EPUB `<dc:creator>` metadata, and editable in the dialog).

## [2026.11.27.05] - 2026-11-27

### Added
- **Book cover menu on Home.** Hovering over a book cover on Home (both the **Continue reading** hero cover and every **Recently read** cover) shows a **…** button in its top-right corner with quick actions: open its **Overview**, **Mark read…** (or edit its read mark), **Remove from recently read** (hides it from Home while keeping your saved place and reading stats; opening it again in the Reader brings it back), **Reset reading data…** (clears its reading time, characters and saved page after confirmation), or **Delete from Library** (with the status bar's Undo).

## [2026.11.27.04] - 2026-11-27

### Changed
- **Faster, smoother UI across the Reader, Library, DuChinese and Read aloud.**
  - Spinners during background work (analysis, downloads, Anki loading and writing-style ratings) now animate at 30 FPS instead of running uncapped without vsync, cutting GPU/CPU usage and avoiding contention with local models.
  - The Reader no longer shapes the entire Table of Contents on every frame while the **Contents** menu is closed, virtualizes long TOC lists, caches dictionary popup layouts before building HTML, caches dictionary image indexes, synthesizes TXT chapter markup lazily, skips redundant font-atlas rebuilds when fonts haven't changed, and keeps `goal-sound` decoding and dictionary deletion off the UI thread.
  - **Library › Books**, **Library › Stats**, **Reading path**, **Mark read**, **DuChinese** and **Changelog** now cache per-frame sorting, series grouping, title widths, read-book vocabulary counts, running-total label placement and timezone lookups, decode book and DuChinese covers off the UI thread with bounded texture caches, and run **Save as image…** layout and cover loading in the background.
  - Marking words known (**A** / **+**) updates your merged known words incrementally instead of rebuilding every word list from scratch.
  - **Read aloud** and **Export audiobook** skip full-book billing work in Local mode, compute Azure book estimates off the UI thread, virtualize chapter lists, skip empty audio caches when scanning audiobook coverage, cache cloned voice references and server registrations, and move preview/voice-designer audio and file operations off the UI thread.
  - Startup memory-maps read-only system fonts instead of copying them into heap RAM, and EPUB extraction, segmentation, word discovery, Anki coverage and the Reading path planner do less redundant work and parallelize more passes.

### Fixed
- **Broken images in the Reader no longer spin at 20 FPS while idle.** Failed images stop requesting repaints, while zoomed images repaint as soon as their sharper background decode finishes.
- **Subscript (`<sub>`) text in the Reader is now positioned below the baseline**, and errors opening Anki's card browser from the dictionary popup are now shown to the user.

## [2026.11.27.03] - 2026-11-27

### Added
- **Prompt before replacing a book with the same title.** Opening or dragging in a file whose title matches a different book already in the Library now asks whether to **Replace** it, **Keep both** or **Cancel** (**Skip** when opening several files at once, with an option to apply the choice to the remaining matches). Replacing updates the Library copy, cover and statistics once the new file finishes analysing, while keeping your reading stats, where you left off, read status, custom columns and reading-path placement.

## [2026.11.27.02] - 2026-11-27

### Added
- **Every column sorts in Characters, Words, Sections and Suggested words.** **Characters** and **Words** now also sort by **Count**, **%**, **Cumulative %**, and (for Characters) **Code point**. **Sections** now sorts by every column — included (**✓**), **#**, **Section**, **Kind**, **Chars**, **Unique**, **New**, **Words**, **Unique w.** and **New w.** — keeping excluded sections (`–`) at the bottom when sorting by **New** or **New w.** **Suggested words** now sorts by every column — ticked (**✓**), **Word**, **Status**, **Occurrences**, **Wrong**, **Dependency**, **Boundary freedom** and **Note** — and your sort choices are remembered between runs.

## [2026.11.27.01] - 2026-11-27

### Changed
- **Upright numbers and Latin letters in vertical mode.** Digits and Latin letters now stack upright top to bottom along the column instead of rotating sideways, with half-em word spaces and vertical forms for ASCII brackets.

## [2026.11.27.00] - 2026-11-27

### Added
- **Vertical reading mode.** The Reader's **Aa** panel has a **Text direction** setting (**Horizontal** / **Vertical**). Choosing **Vertical** lays the book out in columns running top to bottom and right to left on a single landscape page, with vertical punctuation forms (and rotated Latin letters and numbers), ruby annotations beside the column, and right-to-left page turning (**←** or clicking left of the page goes forward; **→** or clicking right goes back). Text selection, search, read-aloud highlighting and the dictionary popup (placed beside the column) all work in vertical mode, and switching back to **Horizontal** restores your one- or two-page choice.

## [2026.11.26.06] - 2026-11-26

### Added
- **Reset all reading stats.** **Settings › Reading stats** has **Reset all reading stats…**. It first shows how many books, hours and characters will go, then removes every book's reading time, characters, days and sessions, and with them the streaks and the speed measured in the Reader. Where you left each book, your daily goals, these settings and the books marked read are kept. A copy of the stats as they were is saved first in hanstat's folder as `reading-stats-before-reset-<date>.sqlite`. If a book is open in the Reader, its timing starts again from the reset.

### Changed
- **New icons.** The emoji and symbols used as icons are now Phosphor icons everywhere: the toolbar and status bar, Home, the Library, the Overview, Settings, DuChinese, the Reader and its dictionary popup, and the saved Overview image. They look the same on Windows, macOS and Linux, and the Settings gear in the status bar is larger.

### Fixed
- **Writing style can be reached in Settings.** With **Keyboard shortcuts** open, the Settings window grew taller than the screen, and only the shortcuts list scrolled. The whole window now scrolls, and the shortcuts list no longer has a scroll box of its own.
- **Letters glued to Chinese characters no longer count as words.** When the segmenter joined Latin letters or digits to Chinese characters (Myself嗯, 地雷x1, 0点), the whole thing was counted as one Chinese word. Such tokens are now cut where the script changes, so only the Chinese part counts. Dictionary words that mix scripts, such as T恤, AA制, B超 and 4S店, stay whole, and so does a word in your user dictionary (for example B站). Every book is analysed again once after updating. On four test novels this removed between 4 and 1,175 such non-words per book, and changed nothing else.

## [2026.11.26.05] - 2026-11-26

### Added
- **TXT books open in the Reader.** **📕 Read** now shows for TXT books too: on the Overview, in the Library, on Home and as the toolbar's **📕 Reader**. Each chapter found by its heading (第1章, 楔子, 番外 …) becomes its own pages, with the heading centred above it, the paragraphs indented, and every heading listed in **Contents**. The text is read with the same encoding detection and chapter splitting as the analysis, so the Reader counts the same characters as the book's statistics. Search, the dictionary popup, Anki cards, Read aloud, audiobook export and reading stats all work as with an EPUB. A very long chapter, or a book with no headings, is split into parts behind the scenes so pages still open quickly. The Reader always detects the encoding itself, even if you chose one by hand for the analysis, and **Learn while reading** does not yet follow your place in a TXT book.

## [2026.11.26.04] - 2026-11-26

### Fixed
- **Back from a search result returns to your reading place.** After **Back to where you were** (or Esc), the Reader showed your page but still remembered the search result's position, so resizing the window, changing a setting in **Aa**, or closing and reopening the book took you to the wrong place. It now returns to exactly where you were reading.

## [2026.11.26.03] - 2026-11-26

### Fixed
- **Search works with the hidden menu bar.** With **Menu bar: Hide until the pointer is at the top** on, the **Back to where you were** bar sat at the top of the window, so reaching for it brought the menu bar out over it. It now sits over the line under the page, and the search sidebar starts below the strip at the top, so neither is covered.

## [2026.11.26.02] - 2026-11-26

### Added
- **Anki cards get audio.** The **+** in the dictionary popup now adds the word and its sentence spoken by the voice chosen in **Read aloud** (Azure or the voice on your computer). In the card setup, `{audio}` is the word and the new `{sentence-audio}` is the sentence; Lapis's **SentenceAudio** field gets `{sentence-audio}` by itself. A sentence already read aloud uses the audio made then. The audio is made in the background, so the popup and the pages don't wait for it. With no voice set up the card is still added, without audio, and its ✔ turns yellow with the reason in its tooltip.
- **Mark words known from the dictionary popup.** Each entry has a ✓ beside the **+**: click it (or press **A** for the first entry) to mark the word known, and again to unmark it. Words that Anki or your word lists already count as known show a blue ✓ that names where they are known from.
- **Search the book with Ctrl+F.** A sidebar opens over the left of the pages with a search box and every match, each with its sentence and chapter. Traditional and Simplified characters find each other, and a match can run across a line break. Click a result (or press Enter for the next one) to open its page with the match highlighted. Your reading place, reading time and stats stay where they were: **Back to where you were** (or Esc) returns you there, and **Keep reading here** makes the result your reading place instead. The sidebar hides when you open a result; Ctrl+F or 🔍 brings it back with the same results.
- **Read aloud controls.** While reading aloud, the bar has buttons to go back a sentence, pause or resume, stop, and go forward a sentence (Ctrl+←, K and Ctrl+→), and a **playback speed** slider from 0.5× to 2× (double-click for normal speed). The speed works for every voice, changes at once on the sentence you're hearing, and needs no new audio. Azure's own speed setting is now called **Voice speed**: it makes the audio again.

## [2026.11.26.01] - 2026-11-26

### Added
- **The Reader's menu bar can hide.** In **Aa**, tick **Menu bar: Hide until the pointer is at the top**. The bar stays out of sight and appears over the pages when you move the pointer to the top of the window. It stays while one of its panels or windows (Aa, Stats, Contents, Read aloud, Dictionaries) is open, and shows for a few seconds when a new notice arrives. The pages are laid out for the whole window and don't move or re-flow when the bar shows or hides; while shown, it covers the top edge of the pages. Dragging a text selection up to the top doesn't bring it out.

## [2026.11.26.00] - 2026-11-26

### Fixed
- **Read aloud turns the page in the middle of a sentence.** When a sentence runs on to the next page, the page now turns as the voice reaches that page's first character, instead of after the whole sentence has been read. This works with both the Azure and the local voice. The timing is estimated from how far the voice is into the sentence's audio, so the turn can come slightly early or late if there is a long pause at a comma just before the page break.

## [2026.11.25.11] - 2026-11-25

### Changed
- **The Reader opens faster and stays responsive while laying out chapters.** Font discovery starts after the first app frame, dictionaries stay loaded when you switch books, and chapter layout can continue over several frames.
- **Reopening an EPUB's Overview is faster.** Once an EPUB has been opened, hanstat can reuse its extracted text while the file's contents match. Report construction and the Library's word-profile work run in the background.
- **Reading Path is faster for large libraries.** Candidate books and series are scored in parallel. The same inputs produce the same reading order.

## [2026.11.25.10] - 2026-11-25

### Fixed
- **Writing-style rating no longer crashes hanstat on computers with less memory.** The model's server kept a cache of every sample it had read, which grew past 9 GB within seconds and ran a 16 GB laptop out of memory; hanstat then closed, and did so again on every start. The cache is off now (it was never used again) and the server stays near 4 GB, with the same ratings. If the computer is short of free memory, rating waits for it (shown in the status bar) instead of starting, and stops if memory runs low while rating. If hanstat closes while the model is loaded, rating is **paused** at the next start until you click **Rate the books without a rating** in Settings (⚙), so a crash can't repeat on every start.

### Changed
- **The model fits your graphics card.** As many of its layers go on the card as its free memory holds, keeping 1 GB for hanstat and the desktop, and the rest run on the CPU: a card with 4 GB or more runs it all, as before; a smaller one (3 GB) now uses what it has instead of failing. Settings shows the split, e.g. “33 of 33 layers on NVIDIA GeForce RTX 5070”. The ratings are the same either way; only the speed differs.

## [2026.11.25.09] - 2026-11-25

### Fixed
- **Series are recognised in more titles, in the right order.** In the Reading path, “Thirty-Six Stratagems 1: …” to “6: …” are now one series in volume order (before, the “Six” of the name was taken as volume 6 for all of them, so they could be read in any order). “Journey to the West 3: Havoc in Heaven (Part 1)” and “Three Kingdoms 7: The Battle of Red Cliffs (Part One)” now join their series as parts of volume 3 and 7. A **Prologue** (also 序章, 楔子, 前传) comes before volume 1, and an **Epilogue** (also 尾声) after the volume it follows (“Three Kingdoms 3 Epilogue” between 3 and 4). A number word in a subtitle (“I’m a Cat 4: Three Cakes”) is no longer taken as a part.

## [2026.11.25.08] - 2026-11-25

### Added
- **Your own voice and message for the daily goal.** Under **Stats › Settings** in the reader, the goal sound has a **Voice** list: the built-in cheer, your designed voices and the local voice's speakers (once downloaded under Read aloud). Pick one, type what it should say (up to 20 characters, so it stays under about 5 seconds), and press **Make**: the voice says it once and it plays from then on. **▶ Play** lets you hear it. Until it is made, or after you change the voice or the message, the built-in cheer plays.

## [2026.11.25.07] - 2026-11-25

### Added
- **A voice cheers when you reach your daily goal.** Along with the glow, a voice says “宝贝！你好厉害哦！你完成今天的目标啦！” when today's goal is met while you read. If read aloud is playing, it pauses for the cheer and goes on after; pausing or stopping it yourself meanwhile leaves it so. Turn the sound off under **Stats › Settings** in the reader, apart from the glow.

## [2026.11.25.06] - 2026-11-25

### Added
- **A glow when you reach your daily goal.** When today's reading goal is met while you read, a rainbow glow runs round the edge of the window for 5 seconds. It shows once a day: not again for paging back under the goal and on, and not when you open a book with the goal already met. A minutes goal shows it as the time is up, without waiting for a page turn. Turn it off under **Stats › Settings** in the reader.
- **Listening can count toward the daily goal.** Settings (⚙) has a new **Daily reading goal** option, **Count listening (read aloud) as reading time**. With it on, time and characters while read aloud plays count toward the goal and its streak, in the reader, on Home and in Library Stats. Reading speed and days read still leave listening out. Off by default.

## [2026.11.25.05] - 2026-11-25

### Added
- **Popup theme.** The reader's **Aa** panel has a new setting under Theme: the dictionary popup can follow the pages' theme (**Same as pages**) or use any of the reader's themes, light or dark, whatever the pages use. It changes an open popup at once, child popups included. Everything in the popup takes the theme's colours: the headword, readings and glossaries, links and tags, frequency ranks, the Anki **+** button, the dictionaries' bars and the scroll bars. Black-and-white glyph images in a dictionary are shown light only in a dark popup. If you already used the reader, your popup stays Catppuccin Mocha, as it was, until you choose another; new installs start with Same as pages.

### Fixed
- **The popup's scroll bar no longer covers the Anki + buttons.** Entries now leave room at their right for the scroll bar, even when it widens under the pointer.

## [2026.11.25.04] - 2026-11-25

### Changed
- **Pages turn only from beside them.** A click on a page no longer turns it; click to the left of the pages to go back and to the right to go forward. Clicks on the text (links, read-aloud jumps, closing popups) work as before, and the keys and mouse wheel still turn pages.
- **The Today ring changes colour as you read.** On Home it starts red, turns orange and then yellow, and is green once the day's goal is met.

## [2026.11.25.03] - 2026-11-25

### Added
- **A Books strip under "Characters read over time".** Under the chart's dates, each book is a bar from the first to the last day you read it. Books read at the same time sit on rows of their own, so reading several at once shows at a glance; books read one after another share a row. Hovering a bar highlights that book on the curve (and hovering a book on the curve highlights its bar); clicking a bar opens the book. Books whose label didn't fit on the chart still get a bar.

## [2026.11.25.02] - 2026-11-25

### Added
- **Characters read over time.** Library Stats › Reading has a new chart: your running total of Chinese characters read, added up day by day, with each book labelled on the curve where you had read half of it. Hover over the curve for the total on a day and what you read that day; click a book's label (or its dot) to open the book. It follows the All time / Year / Month / Week picker, and its dates run by day, week or month depending on how much reading there is to show.
- **Start and finish dates in Mark read.** When marking a book read you can now pick when you read it (both optional, with the same calendar as the Library's date columns). The new chart spreads that book's characters evenly over those days, less whatever the reader already timed, so books read on paper or in another app count too. A start date alone runs to the day you marked it read; a finish date alone counts as one day. Only the chart uses these dates: time, speed and streaks stay what the reader measured.

## [2026.11.25.01] - 2026-11-25

### Added
- **Hover text for the reader's unlabelled parts.** The thin bar along the foot of the pages is your daily reading goal; hovering over it now shows how far you are (e.g. "12 of 30 min, 1,200 of 5,000 characters") and, with both a minutes and a characters goal, that it follows whichever is further behind. The page number explains that it counts pages in the chapter, and **Aa** says what its panel holds.
- **Hover text for Home's Today ring.** It explains that the number is minutes read today across all books and how much of today's goal the ring shows.

### Changed
- **The toolbar's buttons are in a new order.** Where you go comes first: 🏠 Home, 📖 Library, 📕 Reader, then 📂 Open…, then the book's settings as before (Segmenter, forced words, Anki, Encoding for TXT books, Known). 💾 Export now sits at the far right. In a narrow window the buttons wrap onto a second line and Export stays at the top right.

## [2026.11.25.00] - 2026-11-25

### Fixed
- **Large Anki collections open on Linux.** hanstat reads a private copy of the collection, and that copy went into the temp folder, which on many Linux systems (Fedora, Arch, Debian 13 and others) lives in RAM and holds at most half of it. A collection of several hundred MB could fail with "No space left on device" even with plenty of disk space. The copy now goes into hanstat's cache folder on disk (`~/.cache/hanstat/anki-copy` on Linux, hanstat's own folder on Windows and macOS).
- **Clearer message when there isn't room for the copy.** hanstat checks the free space first and says how much the copy needs and how much is free. A copy that fails partway now says it could not be copied, instead of that the collection could not be read.
- **Copies left behind are removed.** If hanstat closed unexpectedly, its copy of the collection stayed behind for up to a day and several could pile up. Now copies no running hanstat is using are removed (all but the one kept for the collection you use), as are copies left in the temp folder by earlier versions.

### Changed
- **The Anki collection is no longer copied in full each time.** hanstat keeps its copy between runs and, when the collection has changed, writes only the parts Anki changed; when it hasn't changed (no reviews since last time), the copy is used as it is. This uses as much disk space as the collection for as long as Anki statistics are on; turning them off removes the copy when hanstat next starts.
- **Known-word shares in the Library are refreshed once** after this update, from the saved word data (no new analysis).

## [2026.11.24.08] - 2026-11-24

### Added
- **Choose the Library's columns.** **☷ Columns…** on Library › Books lets you reorder the columns (drag, or ▲▼), hide the default ones, and add more: Progress, Series, Unique characters, Words for 98%, Known unique words, Unknown words, Known unique characters, Time read, Reading speed, First read, Last read, Finished, Segmenter, Format and Sections. **Reset to default** puts them back.
- **Your own columns.** Add columns of text, numbers, yes/no, a ★ rating or a date, and fill them in right in the table. A deleted column can be put back for a few seconds. The search box also finds books by your text columns, e.g. an Author column.
- **Filter by any column.** Every column has a filter (⏷ funnel by its name): a range, a list to tick, dates, or text. Active filters show above the table and are kept when hanstat closes. **Hide read** is now the Read column's filter ("Not read"), and if it was on, it is set for you.
- **Columns that don't fit go to further pages**, with ◀ ▶. The book, 📕 Read, ✔ and ✖ stay on every page.
- **Progress column.** How far through each book you are in the reader (100% once finished or marked read).
- **Series from the book's metadata.** EPUBs that name their series as calibre writes it (calibre:series, or EPUB 3 collections of type series) are grouped by that, with its volume number, on the reading path and in the Series column; other books still by their title.

### Changed
- **Each chapter's length is saved**, so Home shows how far you are without working it out again each time hanstat starts.
- **The Library is analysed again once after this update** (a new component for the date picker); it happens in the background as after other updates.

## [2026.11.24.07] - 2026-11-24

### Fixed
- **The Mark read window no longer freezes while you change its rule.** "With the N other books read: … more words met 10+ times across books" was worked out again for every step while dragging the % or the times, and with many books marked read each took a noticeable moment, so the window stuttered. It is now worked out in the background: the last figure stays shown, with a spinner, until the new one is ready.
- **Changing "times" on the Reading path no longer piles up work.** The words met across books were worked out again for every step of a drag, each in its own background task, and all of them ran to the end. Now one runs at a time, and once it's done the next is for the value you ended on.

## [2026.11.24.06] - 2026-11-24

### Fixed
- **The reading path no longer piles up work while the Library updates.** After an update, the Library analyses its books again in the background, and each book it finished started the reading path over from scratch, reading every book's word data again, while the earlier attempts kept going. With **Learn while reading** this could keep the path planning for minutes, slow the computer down and use enough memory for hanstat to close. Now only one plan runs at a time, a plan that is no longer needed stops at once, and while books are being analysed the path is planned again at most every 10 seconds (and right away once they're done). Switching between **Learn while reading** and **Study before each book** is quicker too.
- **Only the books that changed are read again.** When the reading path is planned again, books whose word data hasn't changed are reused instead of read from disk. The path is the same as before.
- **Learn while reading uses where words occur after visiting Library Stats.** Opening **Stats** before **Reading path** could leave the path estimating where every book's words occur ("N books use an estimate…") until hanstat was restarted.

## [2026.11.24.05] - 2026-11-24

### Added
- **Home: hanstat now opens on a start page** instead of an empty window. It shows the book you're reading with a large cover, its chapter, how far through you are, the time left at your reading speed and a **Continue reading** button. Next to it, **Today** has a ring that fills towards your daily goal, today's characters and your reading streak; the goal can be set or changed there (**Set a goal…**). Below are your **Recently read** books (click a cover to read it; **Overview** on the cover opens its figures), this year's reading as a calendar a small square a day, and your totals: books finished, time and characters read, and words known.
- **🏠 Home** in the toolbar (Ctrl+H) goes back to it from a book or the Library. On Home, the toolbar leaves out what only applies to an open book.
- **A welcome page** when the Library is empty: a place to drop books, and the three steps to get started.
- **Sharper covers.** Books get a larger cover for Home: new books when they are analysed, books already in the Library the first time Home shows them.

## [2026.11.24.04] - 2026-11-24

### Fixed
- **Chinese text in the reader takes the theme's colour with SimSun and MingLiU.** On a PC without Source Han Serif or Noto Serif, the reader's serif is SimSun (PMingLiU for Traditional), and its Chinese characters were drawn near-white on every theme, almost invisible on light pages; Latin letters and digits were fine. Fonts with built-in small-size bitmaps (SimSun, NSimSun, MingLiU, PMingLiU, MS Mincho, MS Gothic, Gulim, Batang) are now drawn from their outlines, in the theme's colour. Rare characters drawn from SimSun-ExtB anywhere in hanstat are fixed too. Other fonts are unchanged.

## [2026.11.24.03] - 2026-11-24

### Added
- **Keep series together** on **Library → Reading path**. Ticked, the books of a series are read one after another, volume 1, 2, 3…, with no other book between them, in both **Learn while reading** and **Study before each book** and whichever **Best order** you choose. The whole series goes where it is best on the path, counting what its earlier volumes teach for the later ones. A book you're reading still comes first, followed by the rest of its series. An order you set by hand is kept until you click **Use the planner's order**; a volume added since goes after the rest of its series. Unticked (the default) works as before: volumes are read in order, but other books can come between them.
- **hanstat-cli --plan --keep-series** does the same on the command line.

### Fixed
- **Frequency ranks no longer squeeze the popup.** With several frequency lists, a rank that didn't fit at the end of the popup's first line was squashed into the space left, one letter per line, and made the header so tall that the definitions were pushed out of sight. A rank that doesn't fit now starts the next line.

## [2026.11.24.02] - 2026-11-24

### Added
- **Learn while reading: a second Reading path.** **Library → Reading path** now starts in **Learn while reading**: nothing is studied before a book. Each book teaches the words it uses often (90% of those it uses 10+ times, the rule ✔ Mark read uses), and the books are ordered so that each starts as easy as it can. A book's **Beginning** is how much of its first few chapters (20,000 running words) you'd know, counting the words it teaches as you meet them; **Over the book** is the same for the whole book, so a long book that repeats its words is easier than its word count suggests. **Teaches** says how many words it teaches, and its hover how many unknown words you'd meet (per 1,000 running words). **💾** saves the words it teaches.
- **Words met across books count.** A word no single book teaches is learned once it occurs in two or more books, 10+ times in all (the same 10 as above). The reading path counts it, and so does ✔ Mark read: the Mark read window says how many more words a mark adds this way, Library Stats › Books read shows them as **Across books**, and they count as known everywhere. A book marked read keeps its word counts from then on (in `read` in the app folder), so analysing it again or removing it from the Library doesn't change them. Books marked read before this version count once their word data is copied, the first time it starts; a book already gone from the Library still counts its own words, but not towards words across books.
- **The book you're reading comes first.** With Learn while reading, a book you have read past its first 1% of in the reader (📖 37%) is first on the path, most recently read first, and its figures are for the rest of it. An order you set by hand is kept.
- **Best order** chooses what the path makes best. In Learn while reading: **Easiest beginning** (every book as easy to get into as it can be) or **Fewest unknown words** (over all the books, which can put a long book early when the words it teaches make the books after it easier). In Study before each book: **Fewest before any book** (as before) or **Fewest in all**, and with a fixed number of words, **Easiest hardest book** (as before) or **Easiest on average**.
- **hanstat-cli --plan --read** plans learning while reading (`--read-percent`, `--min-count`; defaults from the window); `--objective` is listed in the help. With `--json` each step has `known_at_start`, `known_over_book`, `unknown_met` and `teaches`.

### Changed
- **The Reading path starts in Learn while reading**, including for paths planned before. **Study before each book** is one click away, with your target, number of words and other settings as you left them.
- **Every Library book is analysed once more** in the background the first time this version starts, to keep where its words occur (by chapter) for **Beginning**. Saved analyses make this quick for most books; until a book is done, its figures use an even spread of its words ("an estimate" in the hover).
- **The ✔ Mark read rule and the Reading path's are one setting.** Changing the share or the number of times in either changes both.

## [2026.11.24.01] - 2026-11-24

### Removed
- **Japanese and Korean books are no longer supported.** hanstat is for Chinese books only: the Kiwi and Sudachi analysers, the JLPT, Kaishi 1.5k and Korean 1–6급 word lists, and the Japanese and Korean reading speeds are gone. Every book is analysed as Chinese.
- **The language badge** at the top right of the toolbar is gone, and with it the language choice in the Reading path and Library Stats. The Overview still names the book's script, and the Library's Language column still shows 简体中文 or 繁體中文.
- **Korean and Japanese books leave the Library** the first time this version starts. Their settings files (`anki-ko.json`, `known-ja.json` and so on) and downloaded analysers are left on disk, unused; delete them by hand if you like.
- **hanstat-cli** no longer takes `--lang` or `--kaishi`; `--level N` and `--hsk N` are the same option. TXT files can no longer be read as EUC-KR.

## [2026.11.24.00] - 2026-11-24

### Added
- **📕 Read on each Library book** opens it in the reader straight from the Library, where you left it (Chinese EPUBs, as on the Overview).
- **📕 Reader** next to **Library** goes back to the Library book you last read in the reader, where you left it.

### Changed
- **The Library keeps its own copy of each book.** A book you open or add is copied into the `books` folder in the app folder, and the Library, the reader and everything else read that copy, so the file you added it from can be moved, renamed or deleted. Each book has a folder there with the file under its own name; the same book added twice is stored once. Its reading stats, place, cover, read mark and writing-style rating are the copy's, unchanged.
- **Books already in the Library are copied over once**, in the background, the first time this version starts ("Copying books into the Library" in the status bar); the originals are not touched. A book whose file is gone, or has changed since it was analysed, stays as it was. A book that cannot be copied (a full disk) is read where it is and copied next time.
- **Removing a book from the Library deletes hanstat's copy** once it can no longer be put back; the file you added it from is not touched.
- **Opening a file you edited since adding it adds it as a new book**, instead of replacing the old one, since the Library's copy is the old file.

## [2026.11.23.04] - 2026-11-23

### Changed
- **Suggested words lists only your 5 newest forced words.** **… N more** shows the rest, and **Show fewer** hides them again. The **Forced words** window still lists them all.

## [2026.11.23.03] - 2026-11-23

### Added
- **DuChinese stories as Library books.** **Library › Add from DuChinese…** lists DuChinese's graded stories and courses, with their covers, levels and chapters. Filter by stories or courses and by level, search them, and hide the ones already imported.
- **How much of each story you'd know.** Each story shows the share of running words you know, worked out from its first chapter with your own segmenter and known words, the way the Library counts them. Sort by **Best fit for you** to see the easiest first. The first time, each first chapter is fetched once, which takes a few minutes for the whole list; after that it is instant. Imported stories show the figure for the whole book.
- **Import** fetches a story's chapters and saves it as an EPUB, which is analysed into the Library and opens in the reader like any other book. The chapters are titled with their own Chinese headings. Choose **Simplified** or **Traditional** (DuChinese's own Traditional text, not a conversion), and optionally **Sentence translations**: each paragraph followed by DuChinese's English in small print. Books go to `DuChinese books` in the app folder; the 📂 button chooses another folder.
- **Premium chapters.** **Sign in…** signs in to DuChinese. Your password goes to duchinese.net only and isn't saved. The session it hands back is kept encrypted for your Windows account (in the Keychain on macOS, the keyring on Linux). If you signed up with Apple or Google, you can paste the session from a browser signed in to duchinese.net instead. Signed out, a story with locked chapters is imported with its free ones and marked as such ("1 of 22 · 21 locked"). Signing in later with a subscription adds the rest.
- **New chapters are added as they come out.** Imported stories still being released are checked twice a day (and when the window opens), and new chapters are added to the book. **Check for new chapters** in the window, or **Update** on a story, asks right away, and also picks up chapters DuChinese has edited. Turn off **Add new chapters on their own** to check only by hand.
- **The Library row** of an imported story says where it stands: "DuChinese · 6 chapters", "4 of 10 · ongoing", and "2 new" for a few days after chapters arrive.
- **In the reader**, a story that gets new chapters while it is open says "1 new chapter is out" with **Reload**, which closes the book, adds them and opens it again where you were; otherwise they are added once you close it. On the last chapter of a story still coming out, it says how many more are announced.

### Changed
- **An updated story stays the same book.** Its file changes when chapters are added, but its reading stats, where you left it (in the same chapter), its read mark, its place on the reading path and its writing-style rating all carry over. A read mark keeps the words it counted when you marked the book: new chapters don't add to your known words.

## [2026.11.23.02] - 2026-11-23

### Added
- **Reading stats in the EPUB reader.**
  - The reader times your reading and counts the Chinese characters you page past. Paging back takes them off again, and jumps through the contents or links don't count.
  - It pauses on its own after 5 minutes without input, leaving that idle time out. It also pauses when the window is in the background or a menu is open. **P**, or a click on the session time, pauses and starts it by hand.
  - Under **Stats** in the reader's bar you can choose to start timing only by hand.
  - While **Read aloud** plays, the time counts as listening, kept apart from reading.
- **A line under the pages** shows the session's time, characters and speed, and the time left in the chapter and the book. You can hide it.
- **The Stats panel** in the reader shows this session, today, this book and all books, your streak, and a daily goal in minutes and/or characters. **Discard this session…** takes a session back out.
- **Paging past a book's last page** records it as finished and offers **Mark read**.
- **Library Stats › Reading.** Totals, speed, streaks and books finished, for all time or a year, month, week or day, with ‹ › to step through them.
  - The calendar shows minutes read each day, with goal days ringed and its own year ‹ ›.
  - Charts show time or characters per day or month, and speed per week or day.
  - The table of books read can be filtered the same way; right-click a title to remove its stats.
- **Read so far** on each book's Overview: time, characters, speed, start and finish dates, and the time left at your speed.

### Changed
- **Chinese reading times use your own speed.** Once you've read 10 minutes in the reader, reading times in the Library, on the Overview and in the reader use your speed over the last 30 days. To use a fixed speed instead, turn on **Settings (⚙) › Reading speed › Chinese › Override**.
- **Where you left each book** is kept in the reading-stats database (`reading-stats.sqlite`). Places saved before are still used.
- The first start after updating refreshes each Library row's known-word shares from its saved data. No book is analysed again.

### Fixed
- **Settings and known words could be lost.** If settings, the reading path, Anki, writing-style, known-word or reader settings files couldn't be read, hanstat used to start from defaults and overwrite the file at the next save. Such a file is now kept as `<name>.unreadable-<time>`, and hanstat says so.
- **Saved files survive a power cut.** Every file hanstat saves is now flushed to the disk before it replaces the old one. The settings, reading-path and reader settings files were written in place before.

## [2026.11.23.01] - 2026-11-23

### Added
- **Colour themes for the EPUB reader.** Choose one under **Aa → Theme**: six light themes (Solarized Light, Ecru, Paper, Catppuccin Latte, Rosé Pine Dawn, Gruvbox Light) and ten dark ones (Solarized Dark, Catppuccin Frappé, Macchiato and Mocha, Rosé Pine, Rosé Pine Moon, Gruvbox Dark, Nord, Tokyo Night, Black). The list shows each theme in its own colours. The theme colours the pages, the reader's bar and menus, and the Dictionaries, Anki and Read aloud windows, and is remembered for every book. Each theme uses its palette's own colours, unchanged.
- **Books stay readable on dark pages.** On a dark theme, text a book sets in a dark colour (dark grey, navy) is shown light, and light boxes behind text turn dark. Images are shown as they are.

### Changed
- **Solarized Light uses Solarized's own text colour.** Body text is Solarized's base00, a little lighter than the darker ink the reader used before.
- **Links take the theme's link colour**, in the dictionary popup too, instead of always Solarized blue.

## [2026.11.23.00] - 2026-11-23

### Changed
- **A new look.** The window uses the [Catppuccin](https://catppuccin.com) colours: Mocha on the dark theme and Latte on the light one, following the system's setting as before. Figures sit on raised cards, the current tab is underlined, the toolbar is more compact and fits on one line at the usual window size, and word lengths are shown as bars. On the light theme, coloured text (difficulty, Anki status, warnings) is darkened enough to read easily. Exported images use the same colours.
- **The window opens at three quarters of the screen, centred.** If you resize it, hanstat keeps that size for next time, and a window closed maximised opens maximised. Where it was on the screen is no longer kept: it always opens centred. The window no longer grows to fit the Overview.
- **Clearer type.** On Windows, interface text is set in Segoe UI with Microsoft YaHei, the pair Windows itself uses, and headings and figures in their semibold. On macOS and Linux, hanstat bundles Inter for Latin text and its semibold for headings (SIL Open Font License; see `LICENSE-Inter-font.txt`).

## [2026.11.21.00] - 2026-11-21

### Fixed
- **The local voice fits graphics cards with less memory.** Reading four pieces of text at once (the default) needs about 6.2 GB of graphics memory, so on a 4 GB card such as an RTX 3050 Laptop the voice stopped while loading with `ErrorOutOfDeviceMemory`. hanstat now checks how much memory the graphics card has and reads fewer pieces at once when four won't fit: one on 4 GB, three on 6 GB, four on 8 GB and more. If the card still runs out, for example because another program holds part of its memory, the voice starts again with one fewer, and the sentences that failed are read again. If even one doesn't fit, what doesn't fit goes in the computer's memory, which is slower, and the panel says so. If that fails too, the message says how much memory the voice needs and what to close.
- **See before downloading whether the card is big enough.** Under **Read aloud → This computer**, a note now shows the graphics card's name and memory when it is small for the local voice, and **Advanced → At once** shows how many pieces this card reads at once. The **Unload** tooltip gives the memory actually held.

## [2026.11.20.01] - 2026-11-20

### Added
- **Import and export designed voices.** In **Design a voice**, choose **Import voice…** beside **Kept voices**, or **Export…** next to a saved voice. A `.voice` file keeps the exact saved name, original recording, and transcript. Imported voices appear in Preview and Generate locally. Importing a voice you already have preserves its local name.

## [2026.11.20.00] - 2026-11-20

### Added
- **Select and copy EPUB text.** Drag across text, including across both visible pages, then choose **Copy** from the right-click menu or press Ctrl+C. Copied text keeps paragraph breaks and authored line breaks.
- **Play from here.** Right-click a sentence to start reading aloud from it with the current TTS settings. A click on ordinary text clears the selection while TTS is stopped. During playback, clicking text still jumps to its sentence.

## [2026.11.19.06] - 2026-11-19

### Added
- **Export audiobook.** Choose **Export audiobook…** beside **Read** on a Chinese EPUB’s Overview. Select chapters and save a chaptered M4B or Opus file with optional sentence-timed SRT subtitles. Both formats embed the EPUB cover when available, scaling its longest edge down to 2,048 pixels if needed.
- **Reuse saved speech.** The exporter picks the voice with the most complete selected chapters and generates any missing audio in that voice. With an empty cache, choose an Azure voice, a local preset or a saved local voice. **Open in Reader** uses the export voice for the session and plays saved audio with sentence highlighting, including offline playback.
- **FFmpeg setup.** The exporter uses FFmpeg on PATH when available. On Windows, the dialog can download a checksum-verified copy into hanstat’s app data. On macOS and Linux, put your installed FFmpeg on hanstat’s PATH.

## [2026.11.19.05] - 2026-11-19

### Added
- **Design a voice for reading aloud.** Under **Read aloud → This computer**, choose **Design a voice…** below **Generate locally…**, describe the voice and make a sample. Start with neutral narration or use sentences from the page shown. Play the sample, make another take, then keep it under a name. Kept voices are available in Preview and Generate locally, with controls to play their samples, rename them and confirm deletion.
- **Keep the same voice across books.** Qwen3-TTS VoiceDesign makes the sample once, and Qwen3-TTS Base clones it to read. The sample sets the voice's tone and pace. Its WAV hash identifies its saved audio, so another voice gets its own clips. Samples live in the user's `voices` folder and survive clearing Saved audio.
- **Download the voice models when asked.** The Design window's button downloads the pinned VoiceDesign and Base Q8_0 models, about 4.1 GB, plus any missing server and shared tokenizer. It greys out during downloading and after completion. The three model modes share one guarded server process, switching when needed. Designed voices buffer a few seconds at startup to keep short chapter headings flowing into the narration.

### Fixed
- **The local voice buttons sit directly together.** **Design a voice…** is immediately below **Generate locally…**, with the usual spacing between buttons.

## [2026.11.19.04] - 2026-11-19

### Changed
- **The voice on this computer reads on from one chunk to the next.** Each chunk of paragraphs used to be read as if the book started there, and it began only about 0.1 s after the last one ended, against about 0.7 s between sentences inside a chunk, so every new chunk sounded abrupt. Now the model first reads the end of the sentence before (up to 60 characters), so the chunk's first sentence comes out as a continuation; that part is cut away, keeping the pause after it (now 0.55–0.9 s where chunks meet). A speech recogniser heard nothing of the cut-away part in the test chapter. Making audio takes about 15% longer. Audio made before keeps its old joins: **Delete** this book's local audio and make it again to get the new ones.
- **Long chunks are never cut off.** The model's server stops after 163.8 s of audio unless told otherwise, which a slow voice (or an instruction to read slowly) could reach before the end of a long chunk, silently dropping its last sentences and putting the highlight in the wrong place. Each request now gets room for three times its expected length (within what the model can hold), and a take that still runs to the limit is made again; if that happens twice, those sentences are reported as failed instead of being saved wrong.
- **The Advanced settings explain themselves.** Hovering a setting's name or its slider now says what it changes in what you hear and when to change it: Temperature for a calmer or livelier narrator, Top-p for fewer odd readings, Repetition penalty for stutters, the Detail settings for a cleaner or more natural-sounding voice, Seed for another take, Chunk length for steadier reading, and At once for speed and graphics memory.

## [2026.11.19.03] - 2026-11-19

### Added
- **Read aloud with a voice on this computer.** **Read aloud → Read by** now offers **This computer** next to Azure: Qwen3-TTS 1.7B CustomVoice (Alibaba Qwen, Apache-2.0) runs on your GPU through qwentts.cpp's server (MIT). It is free, needs no key and works offline once downloaded. Everything else works as with Azure: the sentence heard is highlighted, the pages follow, a click reads from a word's sentence and the dictionary popup pauses it.
  - **Nothing is downloaded until you ask.** **Download (2.3 GB)** in the panel fetches the model (Q8_0) and the server, pinned and checked by SHA-256, into the models folder. The button greys out once pressed. The server is built for Windows and Linux (Vulkan: NVIDIA, AMD and Intel GPUs) and for Apple Silicon Macs (Metal).
  - **The model is loaded once.** It loads on first use, in a few seconds (the very first start also compiles the GPU's shaders and takes longer), and stays loaded until hanstat closes or you press **Unload**, which frees its GPU memory (about 4–5 GB with four requests at once).
  - **Voices.** Nine voices, each described in the panel: Vivian, Serena, Uncle Fu, Dylan (Beijing), Eric (speaks Sichuanese), Ryan, Aiden, Ono Anna and Sohee. **Instructions** take free text in any language for tone, pace or emotion, for example 用温柔平稳的语气，语速稍慢. The speed slider is Azure's only: the local voice's pace comes from the instructions.
  - **Preview** reads a few sentences from the page shown with the current settings, so you can hear them before making a chapter. It is not saved.
  - **Advanced** has every setting the model takes: temperature, top-p, top-k and repetition penalty, the same for the fine detail, a seed (another number, another take), the chunk length and how many requests the GPU works on at once (1–4). **Reset to defaults** keeps the voice and instructions.
  - **Steadier reading.** Whole paragraphs, up to 200 characters by default, are read in one request, so the voice keeps the same tone from sentence to sentence instead of starting afresh at each one. The audio is then cut into one clip per sentence by matching its pauses to the text's punctuation (a long pause at a comma stays at the comma), so the highlight follows the voice sentence by sentence and click-to-read still starts at a sentence. Checked with a speech recogniser on 死亡万花筒: every clip of its story chapters says its own sentence. Reading from a sentence not made yet starts with a short chunk, so the sound comes within a second or two.
  - **Generate locally…** (under **Ahead of time**) opens a window with the voices, instructions, preview and advanced settings, and the book's chapters by their table-of-contents names. Each chapter shows its sentences and about how long it lasts, with **All**, **None**, **This one** and **From this one on**. **Generate** makes the chosen chapters four requests at a time, about 20× faster than real time on an RTX 5070, skipping sentences already made, and switches reading aloud to the local voice.
  - **Saved audio.** Each sentence is saved as Ogg Opus (about 30 kbit/s, an hour of speech in about 14 MB), next to the book's Azure MP3s. The two never replace each other: switching back to Azure keeps the local audio, and **Saved audio** has separate rows and **Delete** buttons for each. Each voice, instruction and setting is saved separately.
  - Saved in `reader.json` under `tts` as `source` and `local`. Older versions ignore them.

Every book is analysed again once: the audio codec brought new libraries into the build, and saved analyses are kept per set of libraries.

## [2026.11.19.02] - 2026-11-19

### Added
- **Read aloud.** **Read aloud** in the reader's bar has the book read by an Azure AI Speech neural voice, sentence by sentence, using your own Azure Speech key and region (from the Speech resource's **Keys and Endpoint** page; the free F0 tier gives 500,000 characters a month, and Azure counts each Chinese character twice).
  - **Reading.** **Read from this page** starts at the page's first sentence. The sentence heard is highlighted, the pages turn with it (into the next chapter too), and **Pause**, **Resume** and **Stop** sit in the bar while it reads. While reading, a click on a word reads from its sentence, so you can go back to an earlier one; pages turned by hand stay where they are until the reading comes back to them.
  - **The dictionary popup** pauses the reading while it is open and resumes it when it closes (**Pause while the popup is open**, on by default).
  - **Voices.** Only Chinese neural voices are offered (Mandarin, Taiwanese Mandarin, Cantonese, Wu and the regional ones), from the region's own list. Simplified and Traditional books each keep their voice (Xiaoxiao and HsiaoChen by default). The speed goes from −50% to +100%.
  - **Pausing is smooth.** Pause, Stop, the popup and a click on another sentence fade the voice out over 60 ms (and resuming fades it in over 40 ms) instead of cutting it with a click.
  - **Saved audio.** Every sentence's audio is saved (24 kHz MP3) and reused, so a passage is paid for once, in one folder per book: `read-aloud\<title> [id]` in the cache folder (`%LOCALAPPDATA%\hanstat` on Windows, `~/.cache/hanstat` on Linux). **Ahead of time** makes a chapter's or the whole book's audio now, showing how many characters Azure will bill at most; sentences already saved are skipped. The panel shows the book's saved audio and every book's, each with **Delete**. Each voice and speed is saved separately.
  - **The key is never stored in plain text.** On Windows it is encrypted for your Windows account (DPAPI), on macOS it goes in the Keychain, and on Linux it goes in the keyring (Secret Service: GNOME Keyring, KWallet). It is not in `reader.json`. If the keyring refuses it, the key is used until hanstat closes.
  - Azure's rate limits are respected: a 429 answer makes every request wait (Retry-After).
  - The Flatpak now asks for sound (`--socket=pulseaudio`) and the keyring (`--talk-name=org.freedesktop.secrets`).
  - Saved in `reader.json` as `tts`. Older versions ignore the key.

## [2026.11.19.01] - 2026-11-19

### Changed
- **CC-CEDICT's classifiers get their own line in the popup.** `CL:` and its measure words used to follow the senses on the same line (nervous; tense; scarce; CL:陣); they now start a line below them, also in the glossaries the popup's **+** sends to Anki.

## [2026.11.19.00] - 2026-11-19

### Added
- **Add Anki cards from the popup.** Each entry in the dictionary popup has a **+** at the right of its headword that adds a note for that word to Anki. It is greyed out when the word is already in Anki, and turns into **✔** once added (click it to see the note in Anki's browser). Notes go through AnkiConnect, as Yomitan's do: Anki must be running with the AnkiConnect add-on (2055492159) or one that answers the same way (AnkiConnect Extended, Tsunagi). hanstat never writes to the collection file itself.
  - **Setting up.** **Dictionaries → Anki cards → Set up…** (or the **+** before anything is chosen) picks the deck and note type, then the template of each field, with Yomitan's markers: `{expression}`, `{reading}`, `{main-definition}` (the first dictionary's definitions, also `{glossary-first}`), `{glossary}`, `{sentence}` (the book's sentence with the word in bold), `{cloze-prefix}`, `{cloze-body}`, `{cloze-suffix}`, `{document-title}` (the book's title), `{frequencies}` and `{frequency-harmonic-rank}`. `{audio}`, `{screenshot}` and `{popup-selection-text}` are accepted and left empty, so Yomitan templates work unchanged (HyperTTS can add the audio in Anki). Lapis fields get Yomitan's usual templates on their own: Expression `{expression}`, ExpressionReading `{reading}`, ExpressionAudio `{audio}`, SelectionText `{popup-selection-text}`, MainDefinition `{main-definition}`, Sentence `{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}`, Picture `{screenshot}`, Glossary `{glossary}`, Frequency `{frequencies}`, FreqSort `{frequency-harmonic-rank}`, MiscInfo `{document-title}`; other note types' fields are guessed from their names. Tags default to `hanstat`.
  - **Duplicates.** A word is already in Anki when a note of the same type has the same first field, as in Yomitan; **Notes of every type count** widens that to every note type. Anki itself refuses a duplicate, so a click can never add one twice.
  - **Speed.** The popup shows as fast as before: Anki is asked on a thread of its own after the popup is drawn, and the buttons update a moment later.
  - Glossaries keep their formatting; links to other words become plain text and dictionary images are left out. Words looked up inside a popup have no sentence.
  - Saved in `reader.json` as `anki`. Older versions ignore the key.

## [2026.11.18.06] - 2026-11-18

### Added
- **HSK 2.0 levels.** In Chinese mode the known-words window has an **HSK 2.0 vocabulary** section between HSK 3.0 and TOCFL: checkboxes for levels 1–6 and an **All up to** row. They can be ticked alongside or instead of HSK 3.0 and TOCFL, and the toolbar shows them as `HSK 2.0 1–4`.
  - **The list.** The 2012 revision of the HSK word lists (5,000 entries: 150/150/300/600/1,300/2,500 per level), which the HSK tested until the 2025 syllabus and the HSK Standard Course textbooks teach. Taken from hskhsk.com's lists (MIT) and checked against the official 2012 spreadsheet. Paired entries count as their words (虽然……但是…… gives 虽然 and 但是), and a homograph listed twice counts at its first level (得 is level 2, 得 děi level 4). This gives 4,995 words.
  - **Traditional books.** The list is in Simplified characters; with **Match Traditional ↔ Simplified** on (the default), it matches Traditional books too.
  - **Measured.** On 黄金台, HSK 2.0 1–6 covers 60.4% of running words, HSK 3.0 1–6 covers 71.6%, and both together cover 73.9% (HSK 2.0 1–4: 51.9%, HSK 3.0 1–4: 61.4%). The 2012 list leaves out frequent single-character words that the 2025 syllabus has (道, 中, 时, 事, 手, 可, 后), and forms such as 他们 and 这么.
  - **CLI.** `--hsk2 N` marks levels 1 to N. `--known` includes the HSK 2.0 levels ticked in the window.
  - Saved in `known.json` as `hsk2`. Older versions ignore the key.

## [2026.11.18.05] - 2026-11-18

### Fixed
- **A new word's popup starts at the top.** After scrolling down in the popup, the next word looked up opened scrolled down as far.

## [2026.11.18.04] - 2026-11-18

### Changed
- **Choose which dictionaries start collapsed.** A **Collapsed** checkbox beside each dictionary in **Dictionaries**: its entries start closed in the popup (click its bar there to open them), the others open. It used to be the first three open, whichever they were. The list now has column headings.
- **Resize the popup.** Drag the grip in its corner (the one away from the word). The size is kept when hanstat restarts; **Reset** in **Dictionaries** goes back to the default.
- **A click on a popup closes the popups opened from it.**

### Fixed
- **The popup no longer flickers between two words.** With Shift held on a word whose popup sits above it, the popup could switch back and forth between that word and one from an entry scrolled out of sight (the hidden part lay under the pointer). A popup now only looks up what is visibly under the pointer, on that popup.
- **A popup opened from another is never behind it.** After a click on a popup, the next popup opened from it could show underneath.

## [2026.11.18.03] - 2026-11-18

### Added
- **Look words up in the reader.** Hold Shift with the pointer on a word: its entries in your Yomitan dictionaries open beside it, and the word is highlighted on the page. The longest word starting there comes first, then shorter ones. Traditional text also finds entries that dictionaries list only in Simplified.
  - The popup is dark (Catppuccin Mocha) and set in sans-serif. Entries look as their dictionaries style them: headword badges, numbered senses, examples, pictures. Short senses share a line (说话: *to speak; to say; to talk; …*). Each dictionary's entries sit under a bar that opens and closes (the first three are open); examples behind **▸** open with a click.
  - Hold Shift over a word in the popup, or click a cross-reference, for that word's own popup beside it, up to three deep. Esc closes the topmost popup; a click on the page or a page turn closes them all; ↑ and ↓ scroll it.
  - Frequency lists show each word's rank (说话: Danmei 194, Bilibili 563). A Traditional word shows its Simplified form's rank when that is the more frequent, marked **(简)**: lists made from Simplified text rank the Traditional spelling far down.
  - A lookup in 17 dictionaries (8.9 million entries) takes about 0.1 ms, and the popup shows in the same frame as the pointer reaches the word.
- **CC-CEDICT comes by itself.** With no dictionary installed, opening the reader downloads [CC-CEDICT](https://github.com/MarvNC/cc-cedict-yomitan) (8 MB, under a second), once: delete it and it stays deleted.
- **Dictionaries**, in the reader's bar: import Yomitan dictionaries (.zip; or drop them on the reader). The 17 tried, 590 MB of zips including Wikipedia's 4 million titles, import in 5.4 seconds. Each is kept in hanstat's own files (`dictionaries` in the app folder), about 2.5 times its zip's size. Turn dictionaries on and off, put them in order, delete them; choose the key (Shift, Ctrl, Alt, or none: rest the pointer on the word) and the frequency list that orders entries of the same length.
- **Dictionary updates.** Most dictionaries say where new revisions are published. Those are checked once a day when the reader opens, or with **Check for updates**; **Update to …** downloads and installs the new revision while the old one keeps working until the new one is ready. A check asks only each dictionary's own site. Installing what is found without asking is off unless you turn it on; `HANSTAT_NO_UPDATE` turns checks off.
- `hanstat-cli dict import|list|lookup|bench|check` does the same from the command line.

  Every book is analysed again once: the dictionaries brought new libraries into the build, and saved analyses are kept per set of libraries.

## [2026.11.18.02] - 2026-11-18

### Fixed
- **The reader's font lists open.** Clicking the Serif or Sans-serif box in **Aa** still closed the panel in 2026.11.18.01: egui keeps one open popup per window, so the list replaced the panel. The panel now stays open while you choose, until you click **Aa** again, press Esc or click the page.
- **Esc closes the open menu or panel, not the reader.** With **Aa** or **☰ Contents** open, Esc closed the reader too.

### Changed
- **Contents numbers its entries when the book repeats names.** Some books give every chapter the same title (偷偷藏不住: 偷偷, 偷偷, …; 难哄, 折月亮), so the entries read **1. 偷偷**, **2. 偷偷**, …, numbered at each level; the page heading shows the same. Each entry also shows its length in characters (Chinese characters, letters and digits; no punctuation), and the menu opens at the chapter you are in, no wider than its entries.

## [2026.11.18.01] - 2026-11-18

### Added
- **Read the book.** **📕 Read** beside a Chinese EPUB's title on the Overview opens it in a reader that fills the window, with the book's own layout: its headings, indents, spacing, rules, colours, links and pictures, cover and illustration pages, and ruby (notes above the text). Pages are laid out by hanstat itself for Chinese: lines are justified to a grid of whole characters, never start with closing punctuation (，。」…) or end with opening punctuation (「《“), and never split —— or ……. Books made for vertical reading (most Readmoo ones) are shown horizontally, with their spacing turned to match.
  - **One page or two** side by side (when the window is wide enough), switched in the reader's bar. Turn pages with the arrow keys, Page Up/Down, Space, the mouse wheel, or a click (the left third goes back); Home and End go to the start and end of the chapter, **☰ Contents** to any chapter, Esc back to the statistics. The book reopens where you left it.
  - **Aa** sets the serif and sans-serif fonts, chosen from those installed that have Chinese (or the bundled LXGW WenKai), which one text without a font of its own uses, the text size, the least line spacing and the margins. It stays open while you choose, until you click **Aa** again, press Esc or click the page.
  - The page is Solarized Light. Chapters are prepared in the background as the book opens, and pictures are loaded at the size they are shown.

  Nothing is analysed again.

## [2026.11.18.00] - 2026-11-18

### Changed
- **Library titles are shown in full when there is room.** The Book column of the Library's Books and Reading path tabs is as wide as the longest title, where the window leaves room for it; titles were cut at 300 points (140 with writing style on) however wide the window. It is never narrower than 140 points, and stays the same width while you search. It can no longer be resized by dragging.
- **A book's image lines up its two last cards.** The Vocabulary coverage chart is as tall as the Words to know table beside it.

## [2026.11.17.16] - 2026-11-17

### Added
- **Save the Library as an image.** 💾 Export → **Library as image (PNG)…** draws one long picture, 1920 pixels wide: the whole library at a glance (books, characters, words, reading time, books read, the longest book), then each language with its size, vocabulary and how much of it you know, its books by difficulty, the vocabulary coverage and length-against-difficulty charts, and a card for every book with its cover, script, difficulty, read mark and figures. The Export menu is there with no book open too, for this.
- **Save a book's Overview as an image.** **🖼 Save as image…** at the top right of the Overview (or 💾 Export → **Book as image (PNG)…**) draws the book's cover and title, its difficulty on a scale of the bands, the text's figures, what you know of it, its coverage curve and the words needed for each share of the text.

  Both follow the window's light or dark theme and are saved in the background. Book titles are set in LXGW WenKai, bundled with hanstat (SIL Open Font License; see `LICENSE-LXGWWenKai-font.txt`).
- **What's new.** The first start of a newer version shows the release notes since the version you had, once. Clicking the version number at the bottom right now has **Changelog**, every release's notes.

  This release only records the version you have: its notes show from the next update on.

  Nothing is analysed again.

## [2026.11.17.15] - 2026-11-17

### Changed
- **Chinese books count far fewer non-words.** A segmenter that misplaces a boundary invents a "word" there: 他妈凭什么 became 他/妈凭/什么, 木柯跑 glued a name to a verb, 时此刻 is what was left of 此时此刻. Each occurs once or twice, but together they were about a third of a novel's distinct words. Now a token that no dictionary knows and that the book itself produces fewer than 5 times is split again into dictionary words and the book's own frequent words (its names and terms): 妈凭 → 妈/凭, 木柯跑 → 木柯/跑. On 我在无限游戏里封神 (LTP) the distinct words went from 44,224 to 30,196, and names get back the occurrences that were glued to a neighbour (白柳 18,502 → 19,760). Forced words and known words are never split, and neither is a rare name the text itself gives away: a string that recurs, whose characters occur mostly inside it (衢 of 白衢), and that isn't always next to the same character (三鹦 of 杜三鹦 is).
- **Suggested words** lists names the segmenter still gets wrong in as few as 1% of their occurrences (5% before). Most names are now counted right without forcing them, as the glued forms (骆闻舟面, 戚容道) are split again; those, up to 99% right, are no longer suggested.
- **Idioms count as one word.** The segmenters cut idioms apart (若/有所思, 一/头/雾/水) or glued a name to them (白柳若/有所思, 张傀声/嘶力竭); now each of about 60,000 idioms is one word wherever it occurs, in either script: 若有所思 is counted 122 times in that novel instead of 17. A forced word still wins over an idiom.

  The dictionaries are bundled as headword lists only (`data/chengyu.txt`, `data/extra-words.txt`; see `data/Headwords-LICENSE.txt`), built by `examples/headwords.rs`.

  Every book is segmented again once, as the counts changed: seconds a book with LTP, minutes with CKIP.

## [2026.11.17.14] - 2026-11-17

### Changed
- **The Library analyses its books again only when their counts can change.** It used to also do so when:
  - **a Korean or Japanese word list was imported or changed**: lists only join the segmenter's tokens in Chinese books, so those books' counts never changed;
  - **a release changed the known-word lists' code or the bundled HSK, TOCFL, Korean, JLPT or Kaishi lists**: which words you know already updates the rows from their saved word data;
  - **a release changed how the Library is saved or shown**: 2026.11.17.9 analysed every book again for making one date function public;
  - **a release changed the Library's search**, which also threw away the saved analyses, so books opened slowly once again.

  A release that changes how known-word shares are worked out now updates the rows from their saved word data (milliseconds a book) instead of analysing every book again.

  This release itself analyses the Library once more in the background.

### Fixed
- **2026.11.17.12 analysed every Library book again for nothing.** Its settings and keyboard-shortcut code counted as part of the analysis, so the Library's rows (and the saved analyses) looked out of date although every count was the same. They no longer count.
- **ⓘ explains, hovering doesn't repeat it.** The Overview's **Running words you know**, **Difficulty for you** and **Writing style** tiles showed their whole explanation on hover as well as on ⓘ; now only ⓘ does. The Library's search box likewise shows a short hint, with the explanation on its ⓘ.

## [2026.11.17.12] - 2026-11-17

### Added
- **Keyboard shortcuts.** **Ctrl+O** opens books, **Ctrl+L** shows or hides the Library, **Ctrl+F** goes to the search box: the Characters or Words tab's filter (from the other tabs, the Words tab's), or the Library's search in the Library or with no book open, with its text selected so that typing replaces it. **Ctrl+1**–**Ctrl+6** show the book's tabs (also from the Library), **Ctrl+Page Down** and **Ctrl+Page Up** the next and previous tab (the Library's while it is shown). **Ctrl+K** opens the Known words window, **Ctrl+Shift+K** Anki, **Ctrl+D** Forced words, **Ctrl+,** Settings, and **Esc** closes the window in front. In the Words tab, **Ctrl+C** copies the selected word. Buttons, tabs and search boxes show their shortcut in their hover text. Keys without Ctrl or Alt (Esc, A) do nothing while you type in a text box: there Esc first leaves the box.
- **Change the shortcuts** in ⚙ → **Keyboard shortcuts**: click one and press the new keys (Esc keeps the old ones), ✖ for none, ⟲ for the default, or **Reset all**. Keys another action had are taken from it, with a note saying so; keys that move between or through things (Tab, the arrows, Page Up/Down, Home, End, Enter, Space) or edit text (Ctrl+A, Ctrl+Z, Ctrl+Y) are refused. The Words tab's **A** (mark known) can be changed too. Only the shortcuts you change are saved, in `settings.json`, so the others follow new defaults; a new default never takes keys you chose.

### Fixed
- **The status bar no longer grows to fill the window.** In 2026.11.17.11 it could slide up over the content when the pointer passed over it, and stay there: its layout could take the window's whole height, so its separators and centred items grew with every redraw. It is one line high again, and takes a second or third line only when what it shows doesn't fit (in a narrow window, while books are analysed).

## [2026.11.17.11] - 2026-11-17

### Changed
- **Known words update the Library in seconds.** A Library row now records apart what changes a book's counts (hanstat's analysis, the user dictionary, the word lists given to the segmenter, Match Traditional ↔ Simplified) and what only changes how much of them you know (the known words, **Leave out words that occur only once**). When only the second changed, as after marking words known or a book read, the row is computed again from the book's saved word data, which now also hold its character counts, instead of opening, reading and searching the book for names again. Measured on a Library of 81 novels: about 16 ms a book on one core, against 0.4–1 s a book on all of them before. A book whose file has moved is updated too.
- **Less work while you click.**
  - The known words (Anki plus levels, lists, marked words and read books) are put together again only when one of them changes; before, also on every ticked section and whenever word discovery finished, and each time the Library's rows, its statistics and the reading path were worked out again for nothing. Japanese word-list entries are read with Sudachi once per session instead of every time.
  - **Library → Stats** are counted only while that tab is open.
  - The Library, the books' word data and the known words are saved in the background, a moment after the last change (marking word after word known writes them once), instead of while the window is drawn. Whether each Library book's file is still there is checked in the background every 5 seconds instead of at every frame, so a book on a sleeping drive or a network share no longer stalls the window.
  - Ticking sections looks for suggested words once, 300 ms after the last tick, and stops a search already running; jieba's dictionary is loaded once.
  - The Characters and Words tables filter and sort only when the filter, the sort or the book change, not at every frame.
- **Opening another book stops the analysis still running**, instead of letting it finish unseen. **Changing the segmenter or a TXT's encoding while a book is analysed** analyses it again with the new choice; before, the new choice was shown but the book was analysed with the old one.
- **Settings window.** **⚙** in the status bar opens a window with the settings (Counting, Reading speed, Writing style) instead of a menu that closed at a click elsewhere.
- **The window remembers** its size and place, the tab, the Library's tab, sort and **Hide read**, and the Characters and Words tables' sorts (in `window.ron` next to `settings.json`). It grows to fit the Overview only until it has a size of its own: on the first start, and until you resize it.
- **Colours on the light theme.** Status, difficulty, warning and error colours were made for the dark theme and had a contrast of about 2:1 on the light one (Young 1.9, Moderate 1.8, warnings 2.0). On the light theme they now have darker versions with a contrast of at least 4.5:1; the dark theme is unchanged.
- **ⓘ explains.** The Overview's **Running words you know**, **Difficulty for you** and **Writing style** tiles, the Library's search and the Suggested words' columns have an **ⓘ** that shows their explanation when clicked; before, it was only in a tooltip.
- **The status bar** shows the open book's file name (the full path on hover) and takes a second line when what it shows doesn't fit on one.
- **Releases are numbered with two digits per day**: 2026.11.18.00, .01, … GitHub lists a day's releases by tag name as text, which put 2026.11.17.10 between .2 and .1. Earlier versions update to them as usual.

### Added
- **Sortable Characters and Words tables.** Click **Rank**, **Char** or **Status** (Characters) or **Rank**, **Word**, **Status** or **Length** (Words) to sort; again to reverse. Ties stay in frequency order. The **Word** column can be dragged wider, and long words are cut off at its edge instead of running into the next column.
- **Undo removing a book.** ✖ in the Library takes the book out at once, and **↩ Undo** in the status bar puts it back for 10 seconds; only then are its cover and word data deleted. The ✖ is set a little apart from **✔**.
- **Errors can be dismissed.** Each error above the content has a **✖**, and a new error replaces only an earlier one of the same kind (a failed save no longer hides a failed analysis). The Library's warning line has a ✖ too.

### Fixed
- The hover texts of the Library's search box and of **Rate the books without a rating** had runs of spaces in the middle.

On the first start of this version every Library row is analysed again once, so that its word data hold the character counts, and each book is segmented once more (the analysis code changed): seconds a book with LTP, minutes with CKIP. After that, changes to the known words take the fast way.

## [2026.11.17.10] - 2026-11-17

### Changed
- **Traditional and Simplified characters count as one.** With **Match Traditional ↔ Simplified** on (the default), 說 and 说 are one character wherever characters are counted, as words already were. Before, a Library with books in both scripts counted every such pair twice, in the characters known and in the total, so **Characters known** and **Distinct characters** in Library Stats were too high. A book's Overview, Characters tab and sections count the same way: a book that mixes scripts no longer has two of a character, and pairs such as 髮/發 (both 发) are one. Each character is still listed as the book writes it, the more frequent form where it uses both, and the Characters tab's filter finds it in either script (说 finds 說). Turning the option off counts characters as written again. Words in a book are still counted as written.
- **Traditional books are rated for writing style in Simplified.** The model's examples and its typical rating are Simplified, and it rated Traditional text lower as it was than converted: by 0.19 on 16 Taiwanese editions (61 of 64 samples rose), while Simplified novels converted to Traditional did not move. A Traditional book's samples are now converted character by character before rating; text that mixes scripts is left as it is. Every book is rated again once.

### Fixed
- **llama.cpp no longer outlives hanstat.** If hanstat was closed while the model loaded, crashed or was ended from Task Manager, `llama-server` kept running and holding GPU memory (three left over held 7 GB of a 12 GB card and slowed the next rating run fifteenfold). On Windows it now runs in a job that ends with hanstat, on Linux it is killed when hanstat ends, and closing hanstat while the model loads stops it at once. macOS still relies on hanstat closing normally.

On the first start of this version every Library row is analysed again once.

## [2026.11.17.9] - 2026-11-17

### Added
- **Mark a book read.** The Library's new **Read** column has a **✔** button for each book: of its words that occur at least N times (10 by default), the most frequent P% (90% by default) count as known. The window shows how many words that is, how many of them you didn't know yet, the most frequent of those, and their share of the book's running words; the last P and N are kept in `plan.json`. A read book's ✔ turns green, with when it was marked on hover; click it to change the share or **Unmark read**. The words are saved as they were with the language's known words (`known.json`, `-ko`, `-ja`), so analysing the book again doesn't change them and unmarking takes back exactly those (a word another source marks known stays known). Names count too, which helps the next volume of a series.
  - **Not given to the segmenter.** A read book's words don't join pieces the segmenter split. Feeding thousands of a book's tokens back would carry its segmentation errors (LTP's glued names such as 蒋舸没) to other books, and every mark would invalidate the analysis cache of every Chinese book. Marking a book changes only the known words: the Library's rows are recounted from the saved analyses, about a minute for 81 books.
  - **Reading path.** A read book leaves the path, with a line under it saying how many did. Each step has **✔** to mark it read, beside **✖** (left out without being read).
  - **Library Stats.** Read books stay in every figure. The per-language table has a **Read** column, and a new **Books read** section shows how many, their characters and reading time, the words they count as known (and how many were new), and each read book.
  - **Hide read** next to the Library's search box leaves them out of the list. The **📚** window lists the books read, each removable with ✖ (also those no longer in the Library). The known-words label counts them ("HSK 1–5 + 1 book read").
  - Works for the books of a language not in use too: its known words are changed in its file.

### Changed
- **The README is short:** what hanstat does, how to install it, a page on using it, the command line, where its data is and the licences, with a new screenshot. The details of every feature are in this changelog.
- **Writing style is shown as a percentage of your Library**, in the Overview, the Library and the reading path. The model rates on a scale of 1 (plain) to 9 (near classical Chinese), but books use only a narrow band of it (5.1 to 6.6 in a test library of 70 novels), so the ratings all read alike. Now a rating is placed on a logistic curve fitted to the rated Chinese books of the Library: their median shows as 50%, their 5th and 95th percentiles as 5% and 95%, so whatever band a library's books occupy, they spread over the whole range (in the test library, 0.9% to 97%). Nothing is fixed to one library's numbers; one rated book shows as 50%. The percentage moves as books are rated; the word after it (plain, typical, literary, very literary) is the model's own judgment and doesn't. Hovering a rating shows the model's own number, which is what is kept (`style.json` is unchanged) and what counts toward the difficulty, with the **Weight** in ⚙ per point of it as before.
- **Words marked with + no longer change how books are segmented.** Since 2026.11.17.1 they joined pieces the segmenter split (想/到 → 想到), so each + or − in a Chinese book meant segmenting every Chinese book in the Library again (minutes a book with CKIP). They are the segmenter's own tokens, so joining them elsewhere mostly turned two known tokens into one known word. Now a mark only recounts the books, from the saved analyses. Imported word lists still join split words, as their words come from outside the book (一口气 split as 一/口气 would otherwise never match). To keep a name whole, apply it from Suggested words or type it into **Force a word**, which also splits it off a word it was glued to. If you have words marked with +, the Chinese books are segmented once more after updating.

### Fixed
- The Library's **Difficulty** column sorts: by the share of running words known as counted for the difficulty (the writing style included, while rated), hardest first, books with nothing known last.
- The Library's sortable column headings look clickable: they are underlined under the pointer, which turns into a hand, and their hover text says a click sorts and a second reverses.

## [2026.11.17.8] - 2026-11-17

### Added
- **The Library keeps itself up to date.** Each row records what it was computed from: hanstat's analysis, the user dictionary, the known words (Anki and word lists) and the settings for its language. When any of them changes, the rows affected are analysed again in the background, 5 seconds after the last change, so marking a run of words known costs one update. A change while it runs stops it and it starts afresh after the pause. Rows keep their place and their date; a book removed meanwhile is not brought back. The status bar shows the progress; **Stop** holds it until something changes again. Books of a language not used since hanstat started wait until it is, as do all rows while Anki is still being read. On the first start of this version every row is updated once. Marking Chinese words known changes how books are segmented, so each such update segments the Chinese books again: seconds a book with LTP, minutes with CKIP.
- **⟳ Recalculate library** at the right of the Library's header analyses every book again at once.
- **Sections are kept per book.** The sections you include are saved with the book's Library row and restored when it is opened again; background updates use them too, with the segmenter the book was last analysed with (both were the defaults before).
- **Default reading speeds** in ⚙ (Chinese, Japanese, Korean), saved in `settings.json`, for the Library's and Library Stats' reading times and each book's Overview. An Overview's speed can still be changed for that book alone, with **↺** to go back; opening another book starts from the default again.
- **Force a word by typing it.** The Suggested words tab, and a new **📖 forced words** window from the status bar (for every language), have a **Force a word** box (several words can be separated by spaces) and the list of forced words, each removable with ✖.
- **Forced words are saved** between runs, per language, in `dictionary.txt` (`dictionary-ko.txt`, `dictionary-ja.txt`) next to `settings.json`, in the format `hanstat-cli --dict` reads.

### Changed
- The Library's header no longer has a line of explanation under the tabs; their hover text remains.
- **Suggested words finds names the segmenter glues to the next word.** LTP often keeps a name with a rare character together with the word after it (蒋舸没, 蒋舸问, 蒋舸站), and such a name was never suggested: only a split counted as an error. Now a string inside a longer token that is no dictionary word counts as wrong too (the column is now **Wrong**). The main characters of 默读 (骆闻舟) and 天官赐福 (谢怜) were missing for this reason and are now recommended, with about 19 more names in each of three test novels.
- Suggested words checks CC-CEDICT besides jieba's dictionary for general words, so words like 靠谱, 抛尸, 副市长 are no longer pre-ticked (1–3 fewer non-names per test novel, no name lost).
- The status bar's **✖** that removed all forced words is gone; **Remove all** is next to the list.

## [2026.11.17.7] - 2026-11-17

### Added
- **Leave out words that occur only once** (⚙). A book's words that occur only once (known or not) no longer count toward the unique and running words you know, the difficulty, the top unknown words, the reading path or Library Stats. Off by default, kept in `settings.json`, and used by `hanstat-cli` too. The Overview's **Unique words** tile says when they are left out, and the running-words tile's hover says how many. Word counts and the coverage table still include them; a Library entry's numbers follow when the book is next opened.

## [2026.11.17.6] - 2026-11-17

### Fixed
- **Writing style on AMD GPUs.** On an RX 7600 XT (Windows, Adrenalin 32.0.32015.7029) llama.cpp's Vulkan build crashed with an access violation (0xC0000005) on the first sample of every book, and every book in the Library was marked as not rated within minutes. It works there with cooperative matrices off (`GGML_VK_DISABLE_COOPMAT=1`) or with flash attention off. Now, when llama.cpp crashes while rating, the book is rated again with llama.cpp run more safely: on the GPU without cooperative matrices, then also without flash attention, then on the CPU only; only if it crashes on the CPU too does rating stop, with the error in ⚙. The setting that worked is kept in `style-llama.json` next to `style.json`, so later starts don't crash first, until a new llama.cpp build is downloaded. ⚙ says when a slower setting is in use.
- Writing style: a book that failed because llama.cpp stopped is no longer blamed for it. A crash closes the connection before the process is gone, so the next book used to fail too (connection refused) before llama.cpp was restarted; hanstat now waits up to 3 s for the process to exit.

### Added
- `style.log` lists llama.cpp's devices (`--list-devices`) once per run and gives llama.cpp's exit code when it stops while rating (0xC0000005 is an access violation).

## [2026.11.17.5] - 2026-11-17

### Added
- **Library search.** The Library's **Books** and **Reading path** tabs have a search box that filters the books by title and file name. It is fuzzy: a word's letters need only appear in order (`hp` finds Harry Potter, `黑森` finds 黑暗森林), and several words must all match. A word with `*` (any characters) or `?` (one character) must match the whole title or file name, as in Everything: `三体*` finds the titles that start with 三体, `*.txt` the TXT files. Case is ignored and Traditional characters count as Simplified (`三體` finds 三体). Esc or **✖** clears it. The reading path keeps each book's step number while filtered.
- **Suggested words** have **+** and **−** to mark a word known or unmark it, as in the Words tab, and a **Status** column (Anki, the ticked levels and word lists, or marked). A word marked known is also kept whole by the segmenter from the next analysis.
- **Writing style: rate again.** **Rate the N books without a rating** in the ⚙ menu starts the rater afresh and tries every Chinese book in the Library without a rating, those that failed included. It replaces turning the setting off and on.
- **Writing style: log.** The rater writes what it did to `style.log` next to `style.json`, anew each time it starts: the version and platform, whether llama.cpp and the model are downloaded, each download, llama.cpp's command line and load time, each book's sections and Chinese characters, each sample's position, length and five answers, the book's rating and time, and why a book was not rated. When llama.cpp fails to start or stops while rating, the last 80 lines of its own output are copied in (the CPU-only retry used to overwrite the GPU attempt's). **Open the log** in ⚙ opens it.

### Fixed
- Writing style: an error answer from llama.cpp (HTTP 4xx or 5xx) is reported with its message instead of only its status, and an answer that is not a digit lists the model's most likely tokens. An internal error while rating a book is reported as that book's failure instead of leaving the rater stuck on it.

## [2026.11.17.4] - 2026-11-17

### Added
- **Writing style.** A new **⚙** menu in the status bar, beside the version, has a permanent setting, **Rate writing style with a local AI model** (off by default, saved in `settings.json`). It rates how hard a Chinese book's prose is to read when you know its words: sentence structure, written and classical register, rhetoric and description, what you must infer. Two books with the same share of words known can read very differently.
  - **How.** Qwen3.5-4B (Q4_K_M, Apache-2.0) runs through llama.cpp's server (b12464, MIT), started in the background on a local port: the Vulkan build on Windows x64 and Linux x86-64 (any GPU with a Vulkan driver, else the CPU), the Metal build on Apple Silicon. It rates four samples of 3,000 characters at 30, 45, 60 and 75% of the body text, asking five questions of each (overall, syntax, register, rhetoric, narrative) against five example passages for levels 1, 3, 5, 7 and 9, with the instruction to assume every word is known; each answer counts as the expected value of the digit from the model's probabilities. Samples are not chapters, which run from 600 to 40,000 characters depending on the book, and a paragraph that is a whole chapter is cut to fit.
  - **Downloads.** llama.cpp (38 MB) and the model (2.7 GB) are downloaded on first use, pinned and checked by SHA-256, into the model folder. Nothing leaves the computer.
  - **Speed.** About 5 seconds a book on an RTX 5070; the 70 Chinese novels of a test library took 6 minutes. The Library's Chinese books are rated in the background, the open one first, and the server is stopped after a minute with nothing to rate (freeing the GPU's memory) and when hanstat closes.
  - **Shown** with two decimals and a word (plain, typical, literary, very literary) in the Overview's **Difficulty** tile, in a **Writing style** column of the Library (sortable) and of the reading path, and saved in `style.json` next to `history.json`.
  - **Difficulty** combines it with the words you know: a book rated a point above typical (5.95) counts as **Weight** points less of its running words known (2 by default, set in ⚙; a judgment, not a measurement), one below as more. The Overview, the Library and Library Stats band books by it, and the reading path raises (lowers) each book's target by as much (under a fixed number of words, its reading coverage counts that much lower). Weight 0 shows the rating without counting it.
  - **Checked** on 20 novels: the agreement between samples of one book (ICC) is 0.57 for one sample and 0.84 for the mean of four; the rating correlates −0.54 with the share of words known, and what it adds beyond that repeats between halves of a book's samples (r = 0.62). A first prompt (one question, "ignore vocabulary", only odd levels described) mostly restated the share known (0.13 beyond it). It matched a reader's judgment on the three pairs checked.

## [2026.11.17.3] - 2026-11-17

### Added
- **Linux.** Each release now has `hanstat-x86_64-linux.flatpak`, a Flatpak bundle built in the freedesktop 26.08 SDK (`flatpak/io.github.caocaochan.hanstat.yml`); install it with `flatpak install --user hanstat-x86_64-linux.flatpak`, and Flatpak fetches the runtime from Flathub. It isn't on Flathub.
  - **Fonts.** No CJK font ships with every distribution, so the Flatpak brings its own: Noto Sans CJK SC (BMP CJK, kana, Hangul) and Plangothic P1 and P2 (Extensions B–F and G–H), all SIL OFL 1.1, about 49 MB. Noto's CFF outlines draw correctly in egui, unlike Apple's (checked on Noto Sans CJK SC 2.004). A build run from Cargo has none and uses the system's fonts through fontconfig.
  - **Korean.** Kiwi's Linux library (x86-64 and aarch64, built for glibc 2.17) is downloaded with the model, as on Windows and macOS.
  - **Anki** is found in `~/.local/share/Anki2` (or `$XDG_DATA_HOME/Anki2`), then in Anki's Flatpak (`~/.var/app/net.ankiweb.Anki/data/Anki2`). The Flatpak reads both, read-only.
  - **Folders.** Settings and the Library go in `~/.local/share/hanstat`, the models and saved analyses in `~/.cache/hanstat` (in the Flatpak, under `~/.var/app/io.github.caocaochan.hanstat`). Windows and macOS are unchanged.
  - **Updates.** The Flatpak doesn't update itself (its files are read-only); the version menu says to install the newer bundle.
  - **Drag and drop** works under X11 but not under Wayland, where winit 0.30 doesn't deliver dropped files; the empty window then says to use **Open…** instead. The window has the Wayland app ID `io.github.caocaochan.hanstat`, matching its `.desktop` file.
- CI tests every push on Linux too and builds the Flatpak; releases include it.

## [2026.11.17.2] - 2026-11-17

### Changed
- The Library's **Reading path** and **Stats** tabs no longer have icons, matching **Books**.

## [2026.11.17.1] - 2026-11-17

### Added
- **Library stats.** The Library has a new **📊 Stats** tab beside the reading path. It totals every book of every language from its last analysis (books, characters and kana, running words, reading time at the Overview's speeds, the longest book, and a row per language with its average book and length-weighted share known), then measures the current language's books against what is known now: distinct words and characters across the library, words used by one book and by all, the most frequent words making up 95% and 98% of it, the shares of running words, distinct words and characters known, and the books per difficulty. Charts show book lengths coloured by difficulty, length against the share known, the library's coverage curve and how many books each word appears in, with hover details, and a table lists the 100 unknown words (not names) found in the most books, each with **+** to mark it known as in the Words tab. The vocabulary is counted in the background from the books' word data while the app runs, whatever view is open, each time the books, their word data or the known words change (about 0.5 s for 64 novels, once Anki and the word lists have loaded), and saved in `library-stats.json` (`-ko`, `-ja`), so the tab opens at once with the last count and keeps it on screen until the new one is ready. The library built is shared with the reading path. `hanstat --tab stats` opens it.

## [2026.11.17.0] - 2026-11-17

### Changed
- **History is now the Library.** The toolbar button is **📖 Library**, and the view's heading, hover texts and messages say Library. `hanstat --tab library` and `hanstat-cli --library` are the new names; `--tab history` and `--history` still work. The files keep their names (`history.json`, `covers`, `profiles`), so nothing is lost.

### Fixed
- **The reading path keeps a series in order.** It could put a later volume before an earlier one (`SCI谜案集（第二部）` before `（第一部）`) when the later one was easier. Books whose titles name one series are now read in volume order, with other books between them where that helps: the search only offers a volume once the earlier ones on the path are read, and easiest-first and orders set by hand (including ones saved before) are put in series order. Titles are matched after taking out the volume marker, tags such as `[星际]` or `（完结）`, spaces, punctuation and full-width forms, and folding Traditional to Simplified. Markers are recognised at the end, before a subtitle or at the start, bracketed or not: `第二部`, `第3卷`, `二册`, `卷三`, `上`/`中`/`下`, `上册`, `前篇`/`後編`, `续`, `4巻`, `2권`, `제3부`, `상`/`하`, `Vol. 3`, `Volume IV`, `Book Two`, `Part 5`, `#6`, `2.5`, with Arabic, Chinese (`十二`, `一百零五`, `贰`) and Roman numerals (`III`, `Ⅲ`) and ①②; nested ones too (`第一部（下）`). A book of the series with no number counts as the first; extras (番外, 外传, 外伝) come after every volume. Joined to a title without a space or bracket, only unambiguous markers count (`三体2`, `X第二部`, `X上册`), so `天下` or `1984` stay whole. ⏶⏷ no longer move a volume past an earlier or later one of its series.

## [2026.11.16.9] - 2026-11-16

### Added
- **Reading path.** History has a new **🧭 Reading path** view that orders the analysed books of the current language for reading. Before each book you study some of its unknown words, until a target share of its running words is known (95% by default) or a fixed number of them. Those words stay known for the books after it. Each row shows the share known now, when the path reaches the book and while reading it, the words to study, what reading it next would take instead, and how many of its words earlier books taught. It is recomputed in the background whenever the known words, the books or the settings change: 3–6 s for 69 novels.
  - **Study words that the rest of the library needs.** A word's value is its share of this book's running words plus **Look ahead** (default 2) times its share in every book still to come. On 69 JJWXC novels, for learners knowing HSK 1–3, 1–5 and 1–9 with targets of 95% and 98%, this cut the words studied in all by 20–26% against each book's most frequent unknown words (HSK 1–5, 95%: 34,817 instead of 46,840). The total was lowest at a weight of about 2, so that is the default.
  - **Order.** Orders are compared by their longest study list, then by the words studied in all, and found by beam search, keeping greedy or easiest-first when either does better. Order matters less than the choice of words: easiest-first with the same study words needs 36,801 words with at most 5,319 before one book, against 34,817 and 3,859. On random 7-book subsets, the search matched the best of all 5,040 orders on the longest list in 7 of 8, within 1% in the eighth, and within 0.3% on the total. Comparing every step (largest, then next largest) was tried first and rejected: one book needing about 5,400 words wherever it went set the largest step, and the search traded total words for smaller second and third steps, ending 7% above easiest-first.
  - **Your own order**: ⏶⏷ move a book, and the planner's order is shown beside yours. ✖ leaves a book out. **💾** saves a book's study list (word, tab, count in the book). **Words read N+ times are learned** (off by default) counts incidental learning.
  - **Word data.** Each book's word counts, names and (Japanese) word parts are saved in `profiles/<id>.json.gz` next to `history.json` when it is analysed (about 100 KB per novel), and deleted with its History row. Books analysed by an earlier version have none; **Analyse** reads them again in the background. Settings are in `plan.json`.
- **CLI.** `hanstat-cli file --history` records a book in the History (and its word data) as the window does. `hanstat-cli --plan [--lang zh|ko|ja] [--target P | --learn N] [--incidental M] [--lookahead X] [--objective peak|total] [--width W] [--study-lists DIR] [--json]` prints the reading path against the known words given (`--anki`, `--known`, `--level` …).
- **Open several books at once.** Select several files in **📂 Open…**, drop several onto the window, or pass several to `hanstat.exe`: all but the last are analysed one after another in the background ("Analysing 2 of 4: …" in the status bar, with **Stop**) and added to the History with their covers and word data, with what counts as known in their language when it is loaded. Then the last is opened, so the book shown is the last one analysed. Each uses the current segmenter, its language's dictionary and its default sections, as opening it alone would.
- `hanstat --tab history` and `--tab path` start in the History view.
- `examples/plan_eval.rs` measures the reading path on the books of a History.

### Changed
- Saved analyses are made again once after updating: the analysis fingerprint no longer includes `lib.rs` (its module list) or the History, so later changes there keep them.

## [2026.11.16.8] - 2026-11-16

### Added
- **History.** A new **🕘 History** button in the toolbar lists every book analysed: its cover (EPUBs), length, unique words, the share of running words known, difficulty, reading time and when it was analysed. Columns sort; a title opens the book again; ✖ removes a row. Analysing a book again replaces its row, as does changing its sections, segmenter or what counts as known while it's open. A book is identified by the SHA-256 of its file (a renamed or moved copy is the same book) or by its path (a file changed in place). Saved in `history.json` next to the other settings; cover thumbnails (at most 120 × 168 pixels) go in `covers`, and a row's cover is deleted with it.
- **Keyboard in the Words tab.** ↑/↓ select a word (Page Up/Down, Home and End jump), and the list scrolls to follow; clicking a row selects it too. **A** marks the selected word known, or unmarks a word you marked, like the +/− button. A word known from Anki or a ticked level or list can't be unmarked; **A** on it says so. With the **Not known** filter, a word marked known leaves the list and the next one is selected, so you can work down the list pressing **A**. The keys do nothing while the filter box is being typed in.

## [2026.11.16.7] - 2026-11-16

### Fixed
- **Table rows are vertically centred.** In the Characters, Words, Sections and Suggested words tables, text sat at the top of each row, so numbers and labels looked misaligned against the larger Chinese, Japanese and Korean text. Cells now centre their content, on Windows and macOS alike. Cell text no longer wraps: an over-long section name is clipped instead.

## [2026.11.16.6] - 2026-11-16

From [@linlin56](https://github.com/linlin56)'s [#1](https://github.com/caocaochan/hanstat/pull/1), with fixes.

### Fixed
- **Missing strokes in Chinese and Japanese text on macOS.** egui draws Apple's CFF-outline fonts (Hiragino, PingFang, Apple SD Gothic Neo) with strokes missing (了 as 亅, 我 as 找), and the newest PingFang not at all. hanstat now loads TrueType fonts that ship with macOS first: Heiti SC, then Heiti TC for extra Traditional coverage, AppleGothic for Hangul and Apple Symbols. Only characters none of them has still go to the system's font fallback.

### Added
- **The Mac app updates itself**, like the Windows one: the new `hanstat.app` is unpacked next to the running one and replaces it, and anything that fails puts the old one back. It needs the app out of the folder it was unzipped in (macOS runs it from a read-only copy until it's moved). **2026.11.16.5 can't update itself; download this release once by hand.**
- **The Mac release zip now holds `hanstat.app` alone**, with `hanstat-cli`, the README, changelog and licences inside the bundle (`hanstat.app/Contents/MacOS/hanstat-cli`), so an update replaces all of it. `macos/bundle.sh` builds it on any Mac.

### Changed
- Updates are off on Intel Macs and other platforms without a release of their own, rather than installing a build that can't run there.
- An update can't race the startup clean-up of the previous one: on a slow start the clean-up could delete the new version while it was being unpacked.

## [2026.11.16.5] - 2026-11-16

### Added
- **macOS build.** Releases now include `hanstat-aarch64-apple-darwin.zip` for Apple Silicon Macs (macOS 11 or later): `hanstat.app` and `hanstat-cli`, with the same features as on Windows, Korean included (Kiwi's macOS library is downloaded instead of `kiwi.dll`).
  - **First start.** The app is ad-hoc signed but not notarised, so macOS blocks it the first time; allow it under **System Settings → Privacy & Security → Open Anyway**. `hanstat-cli` needs `xattr -d com.apple.quarantine hanstat-cli` before Terminal will run it.
  - **Where things are saved.** `~/Library/Application Support/hanstat` (models, saved analyses and settings). Anki profiles are looked up in `~/Library/Application Support/Anki2`.
  - **Fonts.** Chinese, Japanese and Korean text is drawn with the system's fonts, found per character through macOS's font fallback.
  - **Not yet.** The Mac version doesn't update itself; download new releases from GitHub. Opening a book from Finder (**Open With**) isn't supported; open it from the app or drag it onto the window.
- **Both platforms are tested.** CI runs the tests on Windows and macOS, and publishes a release only when both pass. Every CI run keeps both packaged builds as downloadable artifacts for 14 days.

## [2026.11.16.4] - 2026-11-16

### Added
- **TOCFL levels.** In Chinese mode the known-words window (now **📚 HSK, TOCFL & word lists**) has checkboxes for TOCFL Novice 1, Novice 2 and Level 1–5, with an **All up to** row like HSK's. They can be ticked alongside or instead of HSK levels, and the toolbar shows both (`HSK 1–3 + TOCFL Novice 1–Level 2`). Level 6 (精通級) has no word list of its own.
  - **The list.** SC-TOP's official 華語八千詞表, edition 2024-09-23 (7,517 entries: 160/234/347/485/1,173/2,342/2,776 per level), from tocfl.edu.tw. Each entry is split into its variants (你/妳, 台灣/臺灣, 爸爸/爸), and both forms of an optional part are kept (車(子) gives 車 and 車子). Zhuyin reading notes are dropped. This gives 7,496 words, each at the first level it appears.
  - **Simplified books.** The list is in Traditional characters. It matches Simplified books when **Match Traditional ↔ Simplified** is on (the default). 着 is added for 著 read zhe/zháo/zhuó (著, 接著, 著急), because character folding keeps 著 as 著. 反复, 答复, 借口 and 复苏 are added for the same reason.
  - **Measured.** On 黄金台 (Simplified), TOCFL Novice 1–Level 5 covers 71.0% of running words, HSK 1–6 covers 68.4%, and both together cover 73.6%.
  - **CLI.** `--tocfl N` marks levels 1 to N (1–2 are Novice 1–2, 3–7 are Level 1–5). `--known` includes the TOCFL levels ticked in the window.
  - Saved in `known.json` as `tocfl`. Older versions ignore the key.

## [2026.11.16.3] - 2026-11-16

### Added
- **Saved analyses.** A book's counts are saved after it is analysed and read back the next time, so reopening a book, or switching back to a segmenter already tried, no longer segments it again. On a 830,000-character novel this takes 0.05 s instead of 45 s with CKIP and 1.3 s with LTP; on a 3.5-million-character one, 0.2 s instead of 2 s with LTP.
  - **When they are used.** Only when everything the counts depend on is unchanged: the extracted text (not the file, so a renamed or moved book still matches, and a TXT read with another encoding doesn't), the language and script, the segmenter and its model or dictionary version, the forced words, the known words given to the segmenter, and hanstat's analysis code. Releases that don't change the analysis keep the saved results; one that does starts afresh. The reports are identical to a fresh analysis.
  - **What never needs a new analysis.** Including or excluding sections, Anki, and vocabulary levels, as before.
  - **Where.** `%LOCALAPPDATA%\hanstat\cache`, one gzip-compressed JSON file per analysis (0.1–7 MB). The folder is kept under 1 GB by deleting the analyses unused the longest. **Notes & method** shows whether the open book was read from a saved analysis and how much is saved, with a **Delete all** button.
  - **Turning it off.** `hanstat-cli --no-cache`, or the environment variable `HANSTAT_NO_CACHE` for both programs. `HANSTAT_CACHE_DIR` moves the folder.
  - **CLI.** The timing line on stderr now shows the analysis time and `(from cache)`.

## [2026.11.16.2] - 2026-11-16

### Changed
- **Japanese reading time.** Reading time for a Japanese book is now measured in characters per minute (300 by default) instead of words per minute. The characters are kanji and kana; punctuation, digits and Latin letters are not counted. The rate is set separately from the Chinese and Korean ones.

### Added
- **Kana count.** For a Japanese book, the Overview's Composition table has a **Kana (total)** row, and the JSON report has `kana_total`.

## [2026.11.16.1] - 2026-11-16

### Added
- **Japanese books.** A book whose kana are at least a tenth as many as its kanji is analysed as Japanese, with the badge 日本語.
  - **Analyser.** Words come from [Sudachi](https://github.com/WorksApplications/sudachi.rs) (v0.7.0) and SudachiDict full (Apache-2.0), which adds proper nouns and set phrases to the core dictionary, so more names and nicknames stay whole. The dictionary (137 MB for 20261015) is downloaded from SudachiDict's newest GitHub release the first time a Japanese book is opened. hanstat checks for a newer release at most once a day, and uses the tested 20261015 if the newest one can't be downloaded or loaded.
  - **Word units.** Sudachi runs in its long-unit mode, so compounds that a dictionary lists whole stay whole (事務所, 一生懸命, 冒険者).
  - **Counting.** Each word is counted by Sudachi's normalized form, which merges inflections and spellings (わかった, 分かる → 分かる; かわいく → 可愛い). The Words tab, exports and CLI show the book's own usual spelling (する and こと, not the normalized 為る and 事).
  - **What isn't a word.** Particles, auxiliaries, punctuation, digits and Latin words are not counted.
  - **Kanji.** Kanji are counted as characters, so a Japanese book has a Characters tab, kanji coverage and known-kanji statistics.
  - **Why Sudachi.** It was chosen over UniDic analysers (Lindera with UniDic 2.1.2 and CWJ 2025.12, Vibrato with CWJ 3.1.1) after a comparison on five novels. It keeps character names whole, which UniDic splits (花邑 → 花 + 邑), and on other words the two were about even.
  - **Dialogue filter.** Before analysis, a filter removes noise Sudachi misreads in dialogue:
    - emphatic small っ (ですっ」);
    - stretched endings (ますぅ, まーす);
    - stutters (い、いいんですか, which Sudachi would read as 行く).
    
    Of 81 changed places judged by hand, it was better in 49 and worse in 6.
- **JLPT levels.** In Japanese mode the known-words window (**📚 JLPT & word lists**) has N5–N1 checkboxes. The levels come from Jonathan Waller's lists, as used by jisho.org, with JMdict ids and spelling fixes from stephenmk/yomitan-jlpt-vocab (CC BY-SA 4.0). The JLPT has published no word list since 2010.
  - **Keys.** The 8,293 entries are keyed by Sudachi's normalized form, giving 7,452 words: N5 639, N4 604, N3 1,579, N2 1,679, N1 2,951. 122 set phrases (気を付ける, ごめんください) are not single words and are left out.
  - **Long words.** A long word that is neither on a list nor in Anki counts as known when all its short-unit parts are known (冒険者 with 冒険 and 者). With this, JLPT N5–N1 cover 75–89% of running words in five test novels, and Kaishi 1.5k adds 2–3 points. Waller's list lacks a few basic words such as 顔.
  - **Imported lists.** Japanese word lists are read with Sudachi, so 分かる, わかる and わかった all mark 分かる.
  - **Anki.** Ticked fields are analysed with Sudachi too, with furigana readings (会[あ]う) removed.
  - **Saved settings.** Japanese settings are saved to `anki-ja.json` and `known-ja.json`.
  - **CLI.** `--lang ja` for `--anki` without a file. `--level N` marks N5 down to N`N` (`--level 3` is N5–N3).
- **Kaishi 1.5k toggle.** The Japanese known-words window has a **Kaishi 1.5k deck** checkbox that marks every word of the [Kaishi 1.5k](https://github.com/donkuri/Kaishi) Anki deck as known. This is for decks studied outside the collection hanstat reads; if the deck is in that collection, tick it in the Anki window instead, so that only the cards you have learned count.
  - **The list.** It holds the Word field of the 1,500 cards of release v2.4.3, keyed by Sudachi like the JLPT list (1,396 words). A set phrase such as お願いします marks each of its words.
  - **Saving.** The choice is saved in `known-ja.json` as `kaishi`.
  - **CLI.** `--kaishi` marks the words for one run; `--known` includes the saved choice.

### Changed
- TXT files: wrapped lines that end in kana are now joined like those ending in kanji.

## [2026.11.16.0] - 2026-11-16

### Added
- **Korean vocabulary levels.** In Korean mode, the known-words window (now **📚 Levels & word lists**) has checkboxes for levels 1–6급. The list is 국립국어원's 국제 통용 한국어 표준 교육과정 vocabulary (2017, revised 2020; 10,635 entries, 9,977 words after splitting variant pairs, merging homographs and dropping affixes). TOPIK publishes no word list of its own; this is the list that TOPIK vocabulary lists by level follow. The list has most 하다/되다 verbs only as their noun plus the 2급 affixes -하다/-되다. So once 2급 is ticked, a book's X하다 or X되다 counts as known when X is in a ticked level. Fifteen words the list teaches only inside a grammar pattern (싶다 from -고 싶다, 때문 from -기 때문에, 듯하다, 척하다, 뿐, 만큼…) are added at that pattern's level, and six (않다, 수, 적, 대로, 탓, 뻔하다) move down to it. On 404호 호러맨스 1, 1–6급 cover 91.0% of running words, with 45.1% at 1급, 64.7% at 1–2급 and 83.3% at 1–4급. CLI: `--level N` marks levels 1 to N in the book's language (`--hsk N` still works for Chinese).

### Changed
- `known.json` and `known-ko.json` store the ticked levels as `levels` instead of `hsk`. Older files are still read. Versions 2026.11.15.1 and earlier don't read the new key, so they show no levels ticked.

## [2026.11.15.1] - 2026-11-15

### Added
- **Known words guide segmentation.** In Chinese books, words from imported word lists and words marked known with **+** now join pieces the segmenter split (就/是 → 就是, 一/口/气 → 一口气), so they count as one known word. A word is joined only where it starts and ends on the segmenter's own boundaries, so it never cuts through a word the model kept whole. Where two known words overlap, neither is joined. HSK levels are not used. With HSK 1–6 as a word list, SIGHAN F1 changed by −0.2 (PKU, LTP), +0.04 (MSR, LTP) and −0.5 (AS, CKIP). Forcing the same words like a user dictionary scored 65–70. After you mark words or import a list, the book is re-segmented when you return to the **Overview** tab. The CLI applies `--known` and `--known-list` words the same way. `examples/known_eval.rs` reproduces the measurement.

### Removed
- The **User dictionary…** button. Forced words come from the **Suggested words** tab; the toolbar shows how many there are, with ✖ to clear them. The CLI's `--dict` is unchanged.

## [2026.11.15.0] - 2026-11-15

### Added
- **Mature by FSRS stability.** The Anki window has a **Mature by FSRS stability** option with a slider (1–365 days). When it's on, a review card is mature once its FSRS stability reaches that many days, instead of at Anki's interval of 21+ days. The interval depends on desired retention: at 90% it is about the stability, above 90% it is shorter and below 90% longer. Stability doesn't change with desired retention, so the same memory strength counts as mature in every preset. Cards with no FSRS data keep the interval rule, and the window says how many of them there are. The setting is saved per language with the rest of the Anki selection. CLI: `--anki-mature-stability DAYS`, where 0 means the interval rule. The JSON report's `anki` object gains `mature_stability_days` and `no_stability`.

### Changed
- **New version numbers.** Releases are now numbered by date, `yyyy.mm.dd.n`, where n counts releases on the same day from 0 (2026.11.15.0, 2026.11.15.1, 2026.11.16.0). This release follows 0.7.1. Version 0.7.1 and earlier can't read the new numbers, so their automatic update reports an unrecognised release tag. Update them once by hand: download the zip and replace the hanstat folder. Updates work automatically from this release on.

### Fixed
- **Suggested words** no longer lists common words such as 什麼, 關係, 朋友 and 廁所. A word inside a longer word that the segmenter kept whole (什麼 in 為什麼, 關係 in 沒關係, 朋友 in 男朋友) was counted as split. Such occurrences now count as kept whole, so **Split** only counts occurrences that a word boundary actually cuts through.
- Suggested words in Traditional Chinese books: the particles that rule out a candidate (麼, 著, 過, 這, 還, 沒, 來…) were only recognised in Simplified. So strings ending in one (什麼, 怎麼) were listed, and phrases containing one (捺著性子) could be pre-ticked on statistical evidence alone.

## [0.7.1] - 2026-11-15

### Fixed
- EPUB chapters with an empty `<title/>` in their head (common in Readmoo/Pubu books made with Sigil) were read as empty: the whole chapter ended up inside the title. XML-style self-closing tags such as `<title/>` and `<a id="x"/>` are now read as empty elements.

## [0.7.0] - 2026-11-15

### Added
- **Korean books.** hanstat now detects the book's language. A book with more Hangul than Chinese characters is analysed as Korean with [Kiwi](https://github.com/bab2min/Kiwi), a Korean morphological analyser (Apache-2.0). Kiwi is downloaded from its GitHub release the first time you open a Korean book: 126 MB, pinned and checked by SHA-256. Korean books are measured in words only, with no character or syllable counts. Words are counted in dictionary form: irregular stems are restored (걸어서 → 걷다), predicates get 다 (먹었어요 → 먹다), and a noun plus 하 is one word (공부했다 → 공부하다). Particles and endings aren't counted. The Overview shows word totals, unique words, word coverage, sentence and paragraph length in words, and reading time in words per minute. The Characters and Suggested words tabs are hidden for Korean books. The user dictionary works for Korean too: Kiwi keeps its words whole as proper nouns.
- **Language badge.** A coloured badge at the right of the toolbar shows the mode: 简体中文, 繁體中文, 简繁混合, 中文 or 한국어. With no book open, click it to choose which language's settings the Anki and word-list windows show.
- **Settings per language.** Anki collection, decks and fields, word lists, marked words and the user dictionary are kept separately for Chinese and Korean. Chinese settings stay in `anki.json` and `known.json`; Korean ones go to `anki-ko.json` and `known-ko.json`. For Korean, every ticked Anki field is analysed with Kiwi, so a card for 먹다 or 먹어요 matches the book's 먹다. Korean word lists are read as Hangul words, one per line.
- TXT files: EUC-KR/CP949 in the encoding menu, Korean chapter headings (제1장, 12화, 프롤로그, 외전…) and hard-wrapped Korean text, whose lines are rejoined with a space.
- CLI: Korean books work the same way. `--known`, `--known-list` and `--anki` use the book's language, and `--lang zh|ko` picks the language for `--anki` without a file.

### Changed
- The JSON report has a new `language` field. Chinese results are otherwise unchanged.

## [0.6.1] - 2026-11-15

### Added
- **Mark single words as known from the Words tab.** Each word that isn't known has a **+** button next to it. Click it to add the word to your known words. Words you marked show **−** instead, which unmarks them. Marked words are saved to `known.json` with your HSK levels and word lists, so they're kept between runs. They count like a word list: they appear with the status "Word list", feed the Overview and difficulty, and make their characters known. The **📚 Known** window lists them, newest first, with ✖ to unmark one and **Clear all**. `hanstat-cli --known` includes them too.

## [0.6.0] - 2026-11-15

### Added
- **HSK levels and word lists as known words.** A new **📚 HSK & word lists** toolbar button opens a window with two parts. You can tick HSK 3.0 levels (1–6 and 7–9, from the 2025 《HSK 考试大纲》, bundled) and import `.txt` word lists. These words count as known alongside young and mature Anki cards, or on their own when Anki is off. They feed the Overview's known-word tiles and difficulty, the export of words you don't know, and the Characters and Words tabs, which show them with the status "Word list". A young or mature Anki status still takes precedence. Choices and imported lists are saved to `%LOCALAPPDATA%\hanstat\known.json`, so they persist between runs. The CLI gets `--known`, `--hsk N` and `--known-list FILE`.

### Changed
- The Characters and Words tabs' status column is now called "Status", and the filter says "Not known"/"Known" instead of "Not young/mature"/"Young or mature".

## [0.5.0] - 2026-11-15

### Added
- **Difficulty rating.** The Overview's Anki section has two new tiles. **Running words you know** is the share of the book's word occurrences that are on a young or mature card, so frequent words weigh more, along with how often an unknown word comes up. **Difficulty for you** rates the book from that share: Easy at 98% or more, Moderate from 95%, Challenging from 90%, Hard from 80%, and Very hard below 80%. These cut-offs follow L2 reading research (Hu & Nation 2000, Laufer 1989). Hover either tile for the counts and the band table. Names don't count as unknown words: any word containing a name from your user dictionary or the recommended Suggested words is left out, as coverage studies do with proper nouns. The CLI prints the same figures with `--anki`, and the JSON report adds `running_words`, `running_chars`, `name_tokens` and `difficulty`.

### Changed
- The main window opens centred on the primary monitor.
- In the Anki window, the deck and field lists fill the width of their column, so the field list's scrollbar is at the window edge instead of next to the longest field name.

## [0.4.2] - 2026-11-15

### Changed
- The Anki window opens larger (780×680 instead of 720×560). The suspended/Traditional↔Simplified options and the Cards/Words/Characters table are pinned to the bottom of the window, so they stay visible when a note type's fields are expanded. Only the deck and field lists scroll, and they use whatever height the window has.

## [0.4.1] - 2026-11-15

### Changed
- hanstat has its own icon, replacing egui's default window icon. `hanstat.exe` and `hanstat-cli.exe` carry it too, so Explorer, shortcuts and pinned taskbar entries show it instead of the generic program icon.

## [0.4.0] - 2026-11-15

### Added
- **Automatic updates.** At startup the app checks GitHub for a newer release. It downloads it in the background, verifies its SHA-256, and replaces `hanstat.exe`, `hanstat-cli.exe` and the docs in place. Then the status bar offers a restart, which reopens the current file and tab. If any step fails, every file is put back. Click the version number in the status bar to check now or to turn automatic updates off. Releases before this one can't update themselves, so download this one by hand.

### Changed
- The release zip no longer has the version in its name. It's always `hanstat-x86_64-pc-windows-msvc.zip`, so this link always downloads the newest build: <https://github.com/caocaochan/hanstat/releases/latest/download/hanstat-x86_64-pc-windows-msvc.zip>. The folder inside it is now just `hanstat`, so to update by hand, replace your `hanstat` folder with the new one.

## [0.3.1] - 2026-11-15

### Fixed
- Dragging the window is smooth again. egui redraws on every move event, and with vsync on, each redraw held up Windows' move loop until the next refresh, so the window lagged behind the cursor. The window now presents without waiting for vsync. egui still only redraws when something changes, so the app doesn't use more GPU while idle.

## [0.3.0] - 2026-11-15

### Added
- **Models are downloaded at startup.** On first start, and whenever a model is missing from the cache folder, the app downloads LTP (32 MB) and CKIP (46 MB) in the background and loads them into memory, so no segmenter has to wait for a download. Progress shows in the status bar. A failed download is reported there and retried when the model is needed. The CLI still downloads only what a run needs.
- **Anki sentence fields are split into words.** If a ticked field value contains sentence punctuation, it's segmented with the book's segmenter and forced words, so every word and character in your example sentences counts as known. Idioms longer than 4 characters count as a whole and by their parts. With Lapis Chinese `Sentence` on the test novel, known unique words rose from 33 to 1,890.

### Changed
- When a book opens, the window grows to fit the whole Overview without scrolling. It also grows again if the Anki section or the "likely names" banner appears afterwards. Growth stops at the bottom of the screen, and a maximised window is left alone.
- The Overview's Anki section is simpler. It now shows two tiles: how many of the book's unique characters and unique words you know (young or mature), with the percentage and the number not known. The per-status columns and the running-text rows are gone. The CLI and the JSON report (`unique_chars`/`unique_words`) follow the same change. The Anki window still shows the full breakdown.

## [0.2.0] - 2026-11-15

### Added
- **Known vocabulary from Anki.** hanstat reads your local Anki collection and classifies the book's words and characters by your cards: mature (interval ≥ 21 days), young, learning, new or not in Anki. The Overview shows coverage of the book's running and unique words and characters. The Characters and Words tabs get an Anki column and a status filter. You can export the book's words that aren't young/mature, ordered by frequency.
- **Choose decks, note types and fields** in the Anki window. A deck includes its subdecks, and you can pick several fields per note type. Choices are saved to `%LOCALAPPDATA%\hanstat\anki.json`, next to the `models` folder.
- **Works while Anki is open.** The collection and its WAL are copied to a temporary folder and read from there. Nothing is written back.
- Traditional and Simplified match each other by default, so Traditional cards count against a Simplified book.
- CLI: `--anki`, `--anki-list`, `--anki-collection`, `--anki-deck`, `--anki-field "Note type:Field"`, `--anki-save`.

## [0.1.0] - 2026-11-14

This is the first release. It is a Windows desktop app (`hanstat.exe`) plus a command-line tool (`hanstat-cli.exe`) for character and word statistics on Chinese `.epub` and `.txt` files.

### Counting
- **Exact Chinese character counts.** A Chinese character is Unicode Script=Han and a letter: every CJK ideograph block (Extensions A–J), compatibility ideographs, 〇 and 々. Punctuation, Latin letters, digits and radicals are reported separately.
- **Normalisation.** Text is NFC-normalised. Variation selectors are dropped and Kangxi radicals are folded to ideographs. Zero-width and soft-hyphen characters are removed. Every change is reported.
- **EPUB reading.** Spine reading order, each document counted once. `<head>`, scripts, styles, ruby annotations, hidden elements and image alt text are excluded. TOC/nav pages are detected and excluded by default. Inline tags never split words, and HTML source line breaks follow CSS rules. DRM-protected books are detected.
- **TXT reading.** Encoding detection covers BOM, UTF-8, BOM-less UTF-16 and GBK/GB18030/Big5, with a manual override. Hard-wrapped lines are rejoined and chapters are detected from headings.
- **Per-section breakdown.** Sections can be included or excluded with instant re-totals, and each shows the new characters and words it introduces.
- **Further statistics:**
  - coverage tables (how many characters or words reach 50–100% of the text);
  - once-only counts;
  - average sentence, paragraph and word length;
  - word-length distribution;
  - Traditional/Simplified detection;
  - reading-time estimate.
- **Export.** Character and word frequency CSV, the full JSON report, and copying the unique lists to the clipboard.

### Word segmentation
- **Three segmenters:**
  - **LTP** perceptron, best on Simplified text;
  - **CKIP** BERT-tiny, best on Traditional text;
  - **jieba**.
- **Auto** (the default) picks LTP or CKIP by detected script, based on a SIGHAN 2005 benchmark (`examples/cws_eval.rs`).
- **User dictionary.** Forced words are always segmented as exactly one word, with any segmenter.
- **Suggested words.** Unsupervised discovery of book-specific names and terms that the segmenter splits. High-confidence ones are pre-ticked, applied with one click, and can be exported as a dictionary. CLI: `--suggest N`, `--auto-dict`.

### Models
- Segmentation models are **not bundled**. They are downloaded on first use from their official Hugging Face repositories, pinned to an exact commit and verified by SHA-256, then cached in `%LOCALAPPDATA%\hanstat\models`. jieba works offline.
