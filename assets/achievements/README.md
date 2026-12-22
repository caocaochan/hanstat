# 夜读 Progress achievements

Each row links the same achievement tier in three styles. The 87 files are standalone, full-colour SVGs on transparent 512 × 512 canvases. Roman numerals are paths. Preserve the aspect ratio, colours and padding when displaying them.

## Selecting an emblem

The [shared catalogue](../../crates/reading-core/src/progress/history/lexicon/journal/awards.rs) defines the stable achievement ID, threshold (`least`) and tier order. This index covers catalogue version 1. Use the same lookup on desktop and Android.

1. Find the achievement by ID. Choose its ordered threshold list for the current language.
2. Find the matching threshold and add one to its zero-based index. For example, `books` with `least = 25` is tier III. Its Moon Gates file is [moon-gates/books-3.svg](moon-gates/books-3.svg).
3. Load `<style>/<id>-<tier>.svg` using the directory name and the decimal tier number. For a single summary emblem, use the highest earned tier. Keep unknown IDs and thresholds unmapped.
4. Keep `reread` hidden until earned. Its name and emblem both reveal the secret. No generic hidden-state icon is included.

Long road uses two threshold sequences. The first value in each row counts Chinese Han characters, Japanese kana and kanji, or Korean syllables. The second counts words in English, German, French and Spanish. Both select the same tier. See [language units](../../crates/reading-core/src/lang.rs).

## File index

| Achievement | ID | Tier | Unlock threshold | Moon Gates | Star Atlas | Night Library |
| --- | --- | --- | --- | --- | --- | --- |
| First book | `first` | I | 1 finished book | [first-1.svg](moon-gates/first-1.svg) | [first-1.svg](star-atlas/first-1.svg) | [first-1.svg](night-library/first-1.svg) |
| Bookshelf | `books` | I | 5 finished books | [books-1.svg](moon-gates/books-1.svg) | [books-1.svg](star-atlas/books-1.svg) | [books-1.svg](night-library/books-1.svg) |
| Bookshelf | `books` | II | 10 finished books | [books-2.svg](moon-gates/books-2.svg) | [books-2.svg](star-atlas/books-2.svg) | [books-2.svg](night-library/books-2.svg) |
| Bookshelf | `books` | III | 25 finished books | [books-3.svg](moon-gates/books-3.svg) | [books-3.svg](star-atlas/books-3.svg) | [books-3.svg](night-library/books-3.svg) |
| Bookshelf | `books` | IV | 50 finished books | [books-4.svg](moon-gates/books-4.svg) | [books-4.svg](star-atlas/books-4.svg) | [books-4.svg](night-library/books-4.svg) |
| Bookshelf | `books` | V | 100 finished books | [books-5.svg](moon-gates/books-5.svg) | [books-5.svg](star-atlas/books-5.svg) | [books-5.svg](night-library/books-5.svg) |
| Long road | `volume` | I | 100,000 units / 50,000 words | [volume-1.svg](moon-gates/volume-1.svg) | [volume-1.svg](star-atlas/volume-1.svg) | [volume-1.svg](night-library/volume-1.svg) |
| Long road | `volume` | II | 1,000,000 units / 500,000 words | [volume-2.svg](moon-gates/volume-2.svg) | [volume-2.svg](star-atlas/volume-2.svg) | [volume-2.svg](night-library/volume-2.svg) |
| Long road | `volume` | III | 3,000,000 units / 1,500,000 words | [volume-3.svg](moon-gates/volume-3.svg) | [volume-3.svg](star-atlas/volume-3.svg) | [volume-3.svg](night-library/volume-3.svg) |
| Long road | `volume` | IV | 10,000,000 units / 5,000,000 words | [volume-4.svg](moon-gates/volume-4.svg) | [volume-4.svg](star-atlas/volume-4.svg) | [volume-4.svg](night-library/volume-4.svg) |
| Long road | `volume` | V | 30,000,000 units / 15,000,000 words | [volume-5.svg](moon-gates/volume-5.svg) | [volume-5.svg](star-atlas/volume-5.svg) | [volume-5.svg](night-library/volume-5.svg) |
| Lamp oil | `hours` | I | 10 hours reading and listening | [hours-1.svg](moon-gates/hours-1.svg) | [hours-1.svg](star-atlas/hours-1.svg) | [hours-1.svg](night-library/hours-1.svg) |
| Lamp oil | `hours` | II | 100 hours reading and listening | [hours-2.svg](moon-gates/hours-2.svg) | [hours-2.svg](star-atlas/hours-2.svg) | [hours-2.svg](night-library/hours-2.svg) |
| Lamp oil | `hours` | III | 300 hours reading and listening | [hours-3.svg](moon-gates/hours-3.svg) | [hours-3.svg](star-atlas/hours-3.svg) | [hours-3.svg](night-library/hours-3.svg) |
| Lamp oil | `hours` | IV | 1,000 hours reading and listening | [hours-4.svg](moon-gates/hours-4.svg) | [hours-4.svg](star-atlas/hours-4.svg) | [hours-4.svg](night-library/hours-4.svg) |
| Old friends | `again` | I | 100 mature Anki words met again | [again-1.svg](moon-gates/again-1.svg) | [again-1.svg](star-atlas/again-1.svg) | [again-1.svg](night-library/again-1.svg) |
| Old friends | `again` | II | 500 mature Anki words met again | [again-2.svg](moon-gates/again-2.svg) | [again-2.svg](star-atlas/again-2.svg) | [again-2.svg](night-library/again-2.svg) |
| Old friends | `again` | III | 2,000 mature Anki words met again | [again-3.svg](moon-gates/again-3.svg) | [again-3.svg](star-atlas/again-3.svg) | [again-3.svg](night-library/again-3.svg) |
| Old friends | `again` | IV | 5,000 mature Anki words met again | [again-4.svg](moon-gates/again-4.svg) | [again-4.svg](star-atlas/again-4.svg) | [again-4.svg](night-library/again-4.svg) |
| Undisturbed | `flow` | I | 30 uninterrupted minutes | [flow-1.svg](moon-gates/flow-1.svg) | [flow-1.svg](star-atlas/flow-1.svg) | [flow-1.svg](night-library/flow-1.svg) |
| Undisturbed | `flow` | II | 60 uninterrupted minutes | [flow-2.svg](moon-gates/flow-2.svg) | [flow-2.svg](star-atlas/flow-2.svg) | [flow-2.svg](night-library/flow-2.svg) |
| Undisturbed | `flow` | III | 120 uninterrupted minutes | [flow-3.svg](moon-gates/flow-3.svg) | [flow-3.svg](star-atlas/flow-3.svg) | [flow-3.svg](night-library/flow-3.svg) |
| Many voices | `authors` | I | 5 distinct authors finished | [authors-1.svg](moon-gates/authors-1.svg) | [authors-1.svg](star-atlas/authors-1.svg) | [authors-1.svg](night-library/authors-1.svg) |
| Many voices | `authors` | II | 10 distinct authors finished | [authors-2.svg](moon-gates/authors-2.svg) | [authors-2.svg](star-atlas/authors-2.svg) | [authors-2.svg](night-library/authors-2.svg) |
| Many voices | `authors` | III | 25 distinct authors finished | [authors-3.svg](moon-gates/authors-3.svg) | [authors-3.svg](star-atlas/authors-3.svg) | [authors-3.svg](night-library/authors-3.svg) |
| Many voices | `authors` | IV | 50 distinct authors finished | [authors-4.svg](moon-gates/authors-4.svg) | [authors-4.svg](star-atlas/authors-4.svg) | [authors-4.svg](night-library/authors-4.svg) |
| Second look | `reread` | I | 1 improved reread | [reread-1.svg](moon-gates/reread-1.svg) | [reread-1.svg](star-atlas/reread-1.svg) | [reread-1.svg](night-library/reread-1.svg) |
| Second look | `reread` | II | 3 improved rereads | [reread-2.svg](moon-gates/reread-2.svg) | [reread-2.svg](star-atlas/reread-2.svg) | [reread-2.svg](night-library/reread-2.svg) |
| Second look | `reread` | III | 10 improved rereads | [reread-3.svg](moon-gates/reread-3.svg) | [reread-3.svg](star-atlas/reread-3.svg) | [reread-3.svg](night-library/reread-3.svg) |

Undisturbed allows pauses of up to two minutes. Second look counts a reread at least 5% faster or with at least 10% fewer lookups. The shared catalogue decides which tiers are earned. The asset paths only identify their artwork.
