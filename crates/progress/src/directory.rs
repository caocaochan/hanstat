//! Every place inside Progress, once. A place keeps the key older versions and
//! saved links use (`tab`), so nothing that points at a report ever breaks.
//! Labels, search words and language rules live here and nowhere else.
use hanstat_reading_core::lang::Lang;
use serde_json::{Value, json};

/// The groups of the rail and of Explore, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub question: &'static str,
}
pub const SECTIONS: [Section; 8] = [
    section("overview", "Overview", "chart", "How is this week going?"),
    section("goals", "Goals", "target", "What am I working towards?"),
    section(
        "reading",
        "Reading",
        "book",
        "How often and how comfortably do I read?",
    ),
    section(
        "vocabulary",
        "Vocabulary",
        "vocabulary",
        "Which words do I know and keep?",
    ),
    section("books", "Books", "books", "What can I read next?"),
    section("anki", "Anki", "flashcard", "Is my study plan working?"),
    section(
        "journal",
        "Journal",
        "calendar",
        "What did I do on a particular day?",
    ),
    section(
        "data",
        "Data & privacy",
        "private",
        "What does the app record?",
    ),
];
const fn section(
    id: &'static str,
    label: &'static str,
    icon: &'static str,
    question: &'static str,
) -> Section {
    Section {
        id,
        label,
        icon,
        question,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// Stable address: `reading/time`.
    pub route: &'static str,
    /// The key in queries, saved views and links.
    pub tab: &'static str,
    /// In the rail and in search results.
    pub label: &'static str,
    /// At the top of its page.
    pub title: &'static str,
    pub icon: &'static str,
    /// Shown in the rail. Details and forms are reached from their page.
    pub listed: bool,
    /// Other words for it, lower case, separated by `|`.
    pub words: &'static str,
}
impl Place {
    pub fn section(&self) -> &'static Section {
        let id = self.route.split('/').next().unwrap_or_default();
        SECTIONS.iter().find(|s| s.id == id).unwrap_or(&SECTIONS[0])
    }
    pub fn applies(&self, lang: Lang) -> bool {
        self.tab != "Characters" || matches!(lang, Lang::Zh | Lang::Ja)
    }
    pub fn label(&self, lang: Lang) -> &'static str {
        if self.tab == "Characters" && lang == Lang::Ja {
            "Kanji"
        } else {
            self.label
        }
    }
    pub fn title(&self, lang: Lang) -> &'static str {
        if self.tab == "Characters" && lang == Lang::Ja {
            "Kanji"
        } else {
            self.title
        }
    }
}
macro_rules! places {
    ($($route:literal $tab:literal $label:literal $title:literal $icon:literal $listed:literal $words:literal)*) => {
        pub const PLACES: &[Place] = &[$(Place {
            route: $route, tab: $tab, label: $label, title: $title, icon: $icon, listed: $listed, words: $words,
        }),*];
    };
}
places! {
    "overview/week" "Overview" "Overview" "Overview" "chart" true "progress|this week|today|how much did i read|minutes|dashboard|summary"
    "overview/dates" "Dates" "Reading by date" "Reading by date" "calendar" false "table|daily table|minutes per day|history of reading|exact values"
    "overview/filters" "Filters" "Reading filters" "Reading filters" "filters" false "period|custom range|filter by book"
    "overview/explore" "Explore" "Find a report" "Find a report" "search" false "all sections|search|menu"
    "goals/list" "Goals" "My goals" "My goals" "target" true "goal|target|deadline|on pace|weekly reading|finish"
    "goals/detail" "Goal detail" "Goal" "Goal" "target" false ""
    "goals/new" "New goal" "Create a goal" "New goal" "plus" true "add goal|set a goal|read more|finish a book|learn words|20 minutes"
    "goals/edit" "Goal" "Goal details" "Create a goal" "pencil" false ""
    "goals/schedule" "Schedules" "Schedules" "Schedule and breaks" "schedule" true "weekdays|rest day|holiday|pause|break|repeat|carry over"
    "goals/milestones" "Milestones" "Milestones" "Milestones" "milestone" true "steps|stages|next step|5000 words"
    "goals/combined" "Combined goals" "Combined goals" "Combined goals" "combine-goals" true "annual|year plan|several goals|weights|objective"
    "goals/simulate" "Try schedule" "Try a schedule" "Try a schedule" "sliders" true "simulate|what if i read more|when will i finish|estimate"
    "reading/activity" "Activity" "Activity" "Reading activity" "reading-log" true "reading activity|sessions|heatmap|when did i read|streak|time per book|statistics"
    "reading/time" "Time" "Time breakdown" "Where my time went" "hourglass" true "time|listening|read aloud|reviewing|mining time|making cards|audio|how long"
    "reading/pace" "Pace" "Reading speed" "Reading speed" "pace" true "pace|speed|cpm|wpm|characters per minute|why am i slower|am i faster"
    "reading/lookups" "Lookups" "Dictionary use" "Dictionary use" "dictionary" true "lookups|dictionary|popup|how often do i look up|interruptions"
    "reading/difficult" "Difficult words" "Difficult words" "Words I keep checking" "words" true "words i keep checking|hard words|looked up again|repeat lookups|forgotten"
    "reading/learned" "Learned" "Words learned" "Words learned while reading" "sprout" true "learned|encounters|how many times|learned from reading|familiar"
    "reading/comfort" "Comfort" "Comfort range" "My comfortable reading range" "book" true "comfort|coverage and speed|too hard|too easy|right level"
    "reading/rereads" "Rereads" "Rereads" "Reading again" "repeat" true "reread|read again|second time|compare readings"
    "vocabulary/growth" "Vocabulary" "Word growth" "Word growth" "chart" true "vocabulary|known words|how many words|why did my vocabulary jump|import jump"
    "vocabulary/word" "Word" "Word history" "Word history" "word-history" false "history of a word"
    "vocabulary/retention" "Cohorts" "Retention" "How well words stick" "check" true "cohorts|retention|forgetting|still mature|mature|lapsed|stick"
    "vocabulary/hanzi" "Characters" "Hanzi" "Hanzi" "glyph" true "characters|kanji|hanzi|glyphs|single characters"
    "vocabulary/lists" "Levels" "Word lists" "Word lists" "word-list" true "levels|hsk|tocfl|jlpt|topik|cefr|word list|exam|curriculum|missing words"
    "vocabulary/common" "Frequency" "Common words" "Common words" "bars" true "frequency|most common|rank|top 1000|corpus"
    "books/library" "Collection" "My Library" "My Library" "books" true "collection|library|my books|length|difficulty|book difficulty"
    "books/coverage" "Coverage" "Coverage" "How much I can read" "chart" true "coverage|percent known|unknown words|how much can i read|book difficulty"
    "books/ready" "Unlocked" "Books I can read" "Books I can read now" "check" true "unlocked|easy enough|what can i read next|95%|98%|newly readable"
    "books/prepare" "Prepare" "Prepare to read" "Prepare to read" "target" true "prepare|study list|can i read this novel yet|words before reading|opening"
    "books/transfer" "Transfer" "Transfer" "What this book taught me" "sprout" true "what a book taught me|transfer|learned from this book|after finishing|other books"
    "books/value" "Productive books" "Learning by book" "Learning by book" "bars" true "productive|words per hour|which book taught me most|compare books"
    "books/again" "Reinforce" "Read again" "Read recent words again" "repeat" true "reinforce|reading order|reading path|recent words|review by reading"
    "anki/reviews" "Anki Today" "Reviews today" "Reviews today" "review" true "anki today|reviews|due|streak|review time"
    "anki/cards" "Mining" "Card creation" "From lookup to review" "add-card" true "mining|cards made|saved words|lookup to card|funnel"
    "anki/forecast" "Forecast" "Forecast" "Vocabulary forecast" "forecast" true "forecast|when will i know|prediction|estimate|new cards run out|plateau"
    "anki/plan" "What if" "Try a study plan" "Try a study plan" "sliders" true "what if|simulator|fewer cards|more cards|workload|review minutes"
    "anki/data" "Import" "Review data" "Review data" "import" true "import|scan anki|progress file|review history|collection|decks|undo import"
    "journal/calendar" "Calendar" "Calendar" "Calendar" "calendar" true "last tuesday|which day|month|heatmap|what did i read"
    "journal/timeline" "Timeline" "Timeline" "Timeline" "timeline" true "timeline|events|story|when did i start"
    "journal/bests" "Records" "Personal bests" "Personal bests" "trophy" true "records|best day|longest|fastest|personal best"
    "journal/recap" "Recap" "Recap" "Reading recap" "sparkle" true "recap|year in review|monthly recap|month in review|share|picture"
    "journal/achievements" "Achievements" "Achievements" "Achievements" "medal" true "achievements|badges|awards|emblems|points"
    "data/privacy" "Privacy" "Data & privacy" "Data & privacy" "private" true "privacy|recording|pause history|sync|backup|export history|storage|repair|what is recorded"
    "data/remove" "Remove history" "Remove history" "Remove history" "trash" false "delete history|erase|clear history|forget"
}

/// By route, key or the label a reader sees.
pub fn find(name: &str) -> Option<&'static Place> {
    PLACES
        .iter()
        .find(|p| p.tab == name || p.route == name)
        .or_else(|| PLACES.iter().find(|p| p.label == name || p.title == name))
}
/// The page a saved or linked key opens. One that is gone opens the Overview.
pub fn resolve(name: &str, lang: Lang) -> &'static Place {
    find(name).filter(|p| p.applies(lang)).unwrap_or(&PLACES[0])
}
fn describe(p: &Place, lang: Lang) -> Value {
    let s = p.section();
    json!({"route":p.route,"tab":p.tab,"label":p.label(lang),"title":p.title(lang),"icon":p.icon,
        "section":s.id,"under":s.label,"listed":p.listed,"danger":p.tab=="Remove history"})
}
/// The rail, Explore and the phone's directory.
pub fn describe_all(lang: Lang) -> Value {
    json!({"sections":SECTIONS.iter().map(|s| {
        json!({"id":s.id,"label":s.label,"icon":s.icon,"question":s.question,
            "places":PLACES.iter().filter(|p| p.section()==s && p.applies(lang)).map(|p| describe(p,lang)).collect::<Vec<_>>()})
    }).collect::<Vec<_>>()})
}
/// Places for what was typed, best first. Nothing here runs anything.
pub fn search(text: &str, lang: Lang) -> Vec<Value> {
    let q = text.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let words = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .collect::<Vec<_>>();
    let mut out = PLACES
        .iter()
        .filter(|p| {
            p.applies(lang) && !matches!(p.tab, "Goal detail" | "Goal" | "Word" | "Explore")
        })
        .filter_map(|p| {
            let names =
                [p.label(lang), p.title(lang), p.tab, p.section().label].map(str::to_lowercase);
            let more = p.words.split('|').collect::<Vec<_>>();
            let score = if names[..3].contains(&q) || more.contains(&q.as_str()) {
                100
            } else if names[..3].iter().any(|n| n.starts_with(&q)) {
                80
            } else if names.iter().any(|n| n.contains(&q)) || more.iter().any(|m| m.contains(&q)) {
                60
            } else {
                // A question shares its telling words with a report.
                let all = format!("{} {}", names.join(" "), p.words);
                let hits = words
                    .iter()
                    .filter(|w| w.len() > 3 && all.contains(*w))
                    .count();
                if hits == 0 {
                    return None;
                }
                20 * hits / words.len().max(1) + hits
            };
            Some((score, p))
        })
        .collect::<Vec<_>>();
    out.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    out.into_iter()
        .take(12)
        .map(|(_, p)| describe(p, lang))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_directory_has_one_address_per_place() {
        for (i, p) in PLACES.iter().enumerate() {
            assert!(
                !PLACES[..i]
                    .iter()
                    .any(|q| q.tab == p.tab || q.route == p.route),
                "{}",
                p.route
            );
            assert_eq!(find(p.tab), Some(p));
            assert_eq!(find(p.route), Some(p));
            assert_eq!(p.section().id, p.route.split('/').next().unwrap());
        }
    }
    #[test]
    fn progress_directory_answers_ordinary_words() {
        let first = |q: &str| search(q, Lang::Zh)[0]["tab"].as_str().unwrap().to_owned();
        for (q, tab) in [
            ("HSK", "Levels"),
            ("mature", "Cohorts"),
            ("speed", "Pace"),
            ("mining", "Mining"),
            ("why am I slower", "Pace"),
            ("year in review", "Recap"),
            ("delete history", "Remove history"),
            ("Can I read this novel yet?", "Prepare"),
        ] {
            assert_eq!(first(q), tab, "{q}")
        }
        assert!(
            search("book difficulty", Lang::Zh)
                .iter()
                .any(|p| p["tab"] == "Collection")
        );
        assert!(search("   ", Lang::Zh).is_empty());
        assert!(search("xyzzy", Lang::Zh).is_empty());
    }
    #[test]
    fn progress_directory_respects_the_language() {
        assert_eq!(resolve("Characters", Lang::Ja).title(Lang::Ja), "Kanji");
        assert_eq!(resolve("Characters", Lang::Ko).tab, "Overview");
        assert_eq!(resolve("a page that is gone", Lang::Zh).tab, "Overview");
        assert!(!describe_all(Lang::Fr).to_string().contains("Hanzi"));
    }
}
