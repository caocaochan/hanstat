//! First-Run & New-Language Setup Wizard (GPUI — KDE HIG Kirigami Assistant layout).
//!
//! Guides fresh installs through choosing studied languages, opting Yes/No into
//! downloading specific analysis models, starter dictionaries, and reader fonts,
//! configuring vocabulary levels, Anki & Sync, and personalizing appearance/goal/mascot.
//! Also reuses the exact same step components in compact `AddLanguages` mode whenever
//! the user later imports a book in an unconfigured language for the first time.

use crate::app::{ActiveModal, SettingsPage, SyncTab, YeduApp};
use crate::components::{
    ButtonVariant, button, card, choice_card, divider_h, inline_banner, kicker, pill_badge,
    progress_bar, segmented_item, segmented_track, toggle_switch,
};
use crate::icons::{FONT_LITERARY, Icon, anki_icon, icon};
use crate::mascot;
use crate::sync_backend::is_dropbox_connected;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    AnyElement, Context, CursorStyle, Div, FontWeight, ObjectFit, SharedString, Stateful, div, img,
    prelude::*, px,
};
use hanstat::known;
use hanstat::settings::MascotDesign;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::models::{
    FONT_DOWNLOADS, FontDownloadSpec, LITERATA, LXGW_WENKAI_SCREEN, NANUM_MYEONGJO, SHIPPORI_MINCHO,
};
use hanstat_reading_core::theme as reader_theme;

/// Which mode the Setup Wizard is running in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WizardMode {
    /// Automatic launch on a brand-new installation.
    FirstRun,
    /// Re-run manually from Settings → System.
    Rerun,
    /// Compact mini-wizard triggered automatically when the user adds a book
    /// in one or more languages they have not set up yet.
    AddLanguages(Vec<Lang>),
}

/// Ordered steps of the Setup Wizard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WizardStep {
    Welcome,
    Languages,
    Models,
    Dictionaries,
    Fonts,
    AiAndTts,
    Vocabulary,
    AnkiAndSync,
    Personalize,
    Finish,
}

impl WizardStep {
    pub fn label(self) -> &'static str {
        match self {
            Self::Welcome => "Welcome",
            Self::Languages => "Languages",
            Self::Models => "Analysis models",
            Self::Dictionaries => "Dictionaries",
            Self::Fonts => "Reader fonts",
            Self::AiAndTts => "AI & Read-aloud",
            Self::Vocabulary => "Vocabulary",
            Self::AnkiAndSync => "Anki & Sync",
            Self::Personalize => "Personalize",
            Self::Finish => "Finish",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Welcome => Icon::House,
            Self::Languages => Icon::Globe,
            Self::Models => Icon::Download,
            Self::Dictionaries => Icon::BookBookmark,
            Self::Fonts => Icon::BookOpen,
            Self::AiAndTts => Icon::Lightbulb,
            Self::Vocabulary => Icon::ListChecks,
            Self::AnkiAndSync => Icon::Cards,
            Self::Personalize => Icon::Sun,
            Self::Finish => Icon::CheckCircle,
        }
    }
}

/// Optional desktop-only local AI & read-aloud capabilities selectable in the wizard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AiFeature {
    Translation,
    WritingStyle,
    LocalTts,
    VoiceDesign,
}

impl AiFeature {
    pub const ALL: [Self; 4] = [
        Self::Translation,
        Self::WritingStyle,
        Self::LocalTts,
        Self::VoiceDesign,
    ];

    pub fn available(self) -> bool {
        match self {
            Self::Translation | Self::WritingStyle => hanstat::models::LLAMA_SERVER.is_some(),
            Self::LocalTts | Self::VoiceDesign => hanstat::models::QWEN_TTS_SERVER.is_some(),
        }
    }

    pub fn is_installed(self) -> bool {
        match self {
            Self::Translation => {
                hanstat::models::LLAMA_CPP.is_cached()
                    && hanstat::models::TRANSLATION_LLM.is_cached()
            }
            Self::WritingStyle => {
                hanstat::models::LLAMA_CPP.is_cached() && hanstat::models::STYLE_LLM.is_cached()
            }
            Self::LocalTts => {
                hanstat::models::QWEN_TTS.is_cached() && hanstat::models::QWEN_TTS_MODEL.is_cached()
            }
            Self::VoiceDesign => {
                hanstat::models::QWEN_TTS.is_cached()
                    && hanstat::models::QWEN_TTS_CODEC.is_cached()
                    && hanstat::models::QWEN_TTS_DESIGN.is_cached()
            }
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Translation => "Offline Reader Translation (Hy-MT3-1.8B)",
            Self::WritingStyle => "Writing Style & Segmentation Review (Qwen3.5-4B)",
            Self::LocalTts => "Local Read-Aloud Voices (Qwen3-TTS CustomVoice)",
            Self::VoiceDesign => "Custom Voice Design (Qwen3-TTS VoiceDesign & Base)",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Translation => "Translation",
            Self::WritingStyle => "Writing style",
            Self::LocalTts => "Read-aloud",
            Self::VoiceDesign => "Voice design",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Translation => {
                "Translates selected sentences or paragraphs locally inside the Reader without internet access."
            }
            Self::WritingStyle => {
                "Rates prose writing style across your Library and optionally reviews Chinese word segmentation locally."
            }
            Self::LocalTts => {
                "Reads books aloud offline with 9 built-in speakers and style prompts (Vulkan/Metal GPU or CPU)."
            }
            Self::VoiceDesign => {
                "Creates a custom local read-aloud narrator from a text description."
            }
        }
    }

    pub fn licence(self) -> &'static str {
        match self {
            Self::Translation => "Apache-2.0 (Tencent) · Includes llama.cpp runtime if needed",
            Self::WritingStyle => {
                "Apache-2.0 (Alibaba Qwen / Unsloth) · Includes llama.cpp runtime if needed"
            }
            Self::LocalTts => {
                "Apache-2.0 / MIT (Alibaba Qwen / qwentts.cpp) · Includes audio tokenizer & tts-server"
            }
            Self::VoiceDesign => {
                "Apache-2.0 / MIT · Shares audio tokenizer & tts-server with CustomVoice"
            }
        }
    }

    /// Download size in MB for this feature alone (including missing shared runtime/codec).
    pub fn download_mb(self) -> f64 {
        let mut bytes: u64 = 0;
        match self {
            Self::Translation => {
                if !hanstat::models::LLAMA_CPP.is_cached() {
                    bytes += hanstat::models::LLAMA_CPP.total_bytes();
                }
                if !hanstat::models::TRANSLATION_LLM.is_cached() {
                    bytes += hanstat::models::TRANSLATION_LLM.total_bytes();
                }
            }
            Self::WritingStyle => {
                if !hanstat::models::LLAMA_CPP.is_cached() {
                    bytes += hanstat::models::LLAMA_CPP.total_bytes();
                }
                if !hanstat::models::STYLE_LLM.is_cached() {
                    bytes += hanstat::models::STYLE_LLM.total_bytes();
                }
            }
            Self::LocalTts => {
                if !hanstat::models::QWEN_TTS.is_cached() {
                    bytes += hanstat::models::QWEN_TTS.total_bytes();
                }
                if !hanstat::models::QWEN_TTS_MODEL.is_cached() {
                    bytes += hanstat::models::QWEN_TTS_MODEL.total_bytes();
                }
            }
            Self::VoiceDesign => {
                if !hanstat::models::QWEN_TTS.is_cached() {
                    bytes += hanstat::models::QWEN_TTS.total_bytes();
                }
                if !hanstat::models::QWEN_TTS_CODEC.is_cached() {
                    bytes += hanstat::models::QWEN_TTS_CODEC.total_bytes();
                }
                if !hanstat::models::QWEN_TTS_DESIGN.is_cached() {
                    bytes += hanstat::models::QWEN_TTS_DESIGN.total_bytes();
                }
            }
        }
        bytes as f64 / 1_000_000.0
    }
}

fn format_size_mb(mb: f64) -> String {
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

/// Explicit Yes/No user consent for downloading each asset category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DownloadConsent {
    #[default]
    Undecided,
    Yes,
    No,
}

#[derive(Clone, Debug)]
pub enum WizardDownloadKind {
    Model(&'static hanstat::models::Model),
    Dict {
        title: &'static str,
        url: &'static str,
    },
    Font(&'static hanstat::models::Model),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WizardDownloadStatus {
    Queued,
    Downloading,
    Done,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct WizardDownloadItem {
    pub title: String,
    pub subtitle: String,
    pub size_mb: Option<f64>,
    pub kind: WizardDownloadKind,
    pub status: WizardDownloadStatus,
}

/// Live state for the Desktop Setup Wizard.
#[derive(Clone, Debug)]
pub struct WizardState {
    pub mode: WizardMode,
    pub step: WizardStep,
    pub selected_langs: Vec<Lang>,
    pub models_consent: DownloadConsent,
    pub selected_model_ids: Vec<&'static str>,
    pub dicts_consent: DownloadConsent,
    pub selected_dict_ids: Vec<&'static str>,
    pub show_all_dicts: bool,
    pub fonts_consent: DownloadConsent,
    pub selected_font_ids: Vec<&'static str>,
    pub show_all_fonts: bool,
    pub ai_consent: DownloadConsent,
    pub selected_ai_features: Vec<AiFeature>,
    pub vocab_lang_tab: Option<Lang>,
    pub mascot_lang_tab: Option<Lang>,
    pub downloads: Vec<WizardDownloadItem>,
    pub downloads_started: bool,
    pub downloads_finished: bool,
}

impl Default for WizardState {
    fn default() -> Self {
        Self::new(WizardMode::FirstRun, &[Lang::Zh], &[])
    }
}

impl WizardState {
    pub fn new(mode: WizardMode, initial_langs: &[Lang], installed_dict_titles: &[String]) -> Self {
        let selected_langs = match &mode {
            WizardMode::AddLanguages(langs) => {
                let mut v = Vec::new();
                for &l in langs {
                    if !v.contains(&l) {
                        v.push(l);
                    }
                }
                if v.is_empty() { vec![Lang::Zh] } else { v }
            }
            WizardMode::FirstRun => {
                if initial_langs.is_empty() {
                    Vec::new()
                } else {
                    initial_langs.to_vec()
                }
            }
            WizardMode::Rerun => {
                if initial_langs.is_empty() {
                    vec![Lang::Zh]
                } else {
                    initial_langs.to_vec()
                }
            }
        };
        let mut st = Self {
            mode: mode.clone(),
            step: WizardStep::Welcome,
            selected_langs,
            models_consent: DownloadConsent::Undecided,
            selected_model_ids: Vec::new(),
            dicts_consent: DownloadConsent::Undecided,
            selected_dict_ids: Vec::new(),
            show_all_dicts: false,
            fonts_consent: DownloadConsent::Undecided,
            selected_font_ids: Vec::new(),
            show_all_fonts: false,
            ai_consent: DownloadConsent::Undecided,
            selected_ai_features: Vec::new(),
            vocab_lang_tab: None,
            mascot_lang_tab: None,
            downloads: Vec::new(),
            downloads_started: false,
            downloads_finished: false,
        };
        let steps = st.steps();
        st.step = steps[0];
        st.seed_recommended_selections(installed_dict_titles);
        st
    }

    /// Ordered active steps for the current mode & language selection.
    pub fn steps(&self) -> Vec<WizardStep> {
        match &self.mode {
            WizardMode::FirstRun | WizardMode::Rerun => {
                let mut steps = vec![
                    WizardStep::Welcome,
                    WizardStep::Languages,
                    WizardStep::Models,
                    WizardStep::Dictionaries,
                    WizardStep::Fonts,
                ];
                if AiFeature::ALL.iter().any(|f| f.available()) {
                    steps.push(WizardStep::AiAndTts);
                }
                steps.extend([
                    WizardStep::Vocabulary,
                    WizardStep::AnkiAndSync,
                    WizardStep::Personalize,
                    WizardStep::Finish,
                ]);
                steps
            }
            WizardMode::AddLanguages(langs) => {
                let mut steps = Vec::new();
                let has_cjk_model = langs
                    .iter()
                    .any(|&l| hanstat::models::analysis_model_for(l).is_some());
                if has_cjk_model {
                    steps.push(WizardStep::Models);
                }
                steps.push(WizardStep::Dictionaries);
                steps.push(WizardStep::Fonts);
                steps.push(WizardStep::Vocabulary);
                steps.push(WizardStep::AnkiAndSync);
                steps.push(WizardStep::Finish);
                steps
            }
        }
    }

    pub fn active_langs(&self) -> &[Lang] {
        &self.selected_langs
    }

    /// Pre-check 1 recommended model, 1 primary starter dictionary, and 1 signature
    /// font per chosen language/script (skipping already-installed items).
    pub fn seed_recommended_selections(&mut self, installed_dict_titles: &[String]) {
        self.selected_model_ids.clear();
        self.selected_dict_ids.clear();
        self.selected_font_ids.clear();

        let langs = self.selected_langs.clone();
        for &lang in &langs {
            if let Some(m) = hanstat::models::analysis_model_for(lang)
                && !m.is_cached()
                && !self.selected_model_ids.contains(&m.id)
            {
                self.selected_model_ids.push(m.id);
            }
            if let Some(primary) = primary_starter_dict(lang) {
                let installed = is_dict_installed(primary, installed_dict_titles);
                if !installed && !self.selected_dict_ids.contains(&primary.id) {
                    self.selected_dict_ids.push(primary.id);
                }
            }
            let sig = signature_font_for(lang);
            if let Some(m) = hanstat::models::by_id(sig.model.id)
                && !m.is_cached()
                && !self.selected_font_ids.contains(&m.id)
            {
                self.selected_font_ids.push(m.id);
            }
        }
        if self
            .vocab_lang_tab
            .is_none_or(|l| !self.selected_langs.contains(&l))
        {
            self.vocab_lang_tab = self.selected_langs.first().copied();
        }
        if self
            .mascot_lang_tab
            .is_none_or(|l| !self.selected_langs.contains(&l))
        {
            self.mascot_lang_tab = self.selected_langs.first().copied();
        }
    }

    /// Build the concrete download queue from current Yes/No consents and selections.
    pub fn build_download_queue(
        &self,
        installed_dict_titles: &[String],
    ) -> Vec<WizardDownloadItem> {
        let mut out = Vec::new();
        if self.models_consent == DownloadConsent::Yes {
            for &id in &self.selected_model_ids {
                if let Some(m) = hanstat::models::by_id(id)
                    && !m.is_cached()
                {
                    out.push(WizardDownloadItem {
                        title: m.title.to_owned(),
                        subtitle: "Analysis model".to_owned(),
                        size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                        kind: WizardDownloadKind::Model(m),
                        status: WizardDownloadStatus::Queued,
                    });
                }
            }
        }
        if self.dicts_consent == DownloadConsent::Yes {
            for spec in hanstat_dict::defaults::ALL {
                if self.selected_dict_ids.contains(&spec.id)
                    && !is_dict_installed(spec, installed_dict_titles)
                {
                    out.push(WizardDownloadItem {
                        title: spec.title.to_owned(),
                        subtitle: format!("{} dictionary", spec.lang.name()),
                        size_mb: None,
                        kind: WizardDownloadKind::Dict {
                            title: spec.title,
                            url: spec.url,
                        },
                        status: WizardDownloadStatus::Queued,
                    });
                }
            }
        }
        if self.fonts_consent == DownloadConsent::Yes {
            for spec in FONT_DOWNLOADS {
                if self.selected_font_ids.contains(&spec.model.id)
                    && let Some(m) = hanstat::models::by_id(spec.model.id)
                    && !m.is_cached()
                {
                    out.push(WizardDownloadItem {
                        title: spec.label.to_owned(),
                        subtitle: "Reader font".to_owned(),
                        size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                        kind: WizardDownloadKind::Font(m),
                        status: WizardDownloadStatus::Queued,
                    });
                }
            }
        }
        if self.ai_consent == DownloadConsent::Yes {
            let want_trans = self.selected_ai_features.contains(&AiFeature::Translation)
                && AiFeature::Translation.available();
            let want_style = self.selected_ai_features.contains(&AiFeature::WritingStyle)
                && AiFeature::WritingStyle.available();
            let want_tts = self.selected_ai_features.contains(&AiFeature::LocalTts)
                && AiFeature::LocalTts.available();
            let want_design = self.selected_ai_features.contains(&AiFeature::VoiceDesign)
                && AiFeature::VoiceDesign.available();

            if (want_trans || want_style) && !hanstat::models::LLAMA_CPP.is_cached() {
                let m = &hanstat::models::LLAMA_CPP;
                out.push(WizardDownloadItem {
                    title: m.title.to_owned(),
                    subtitle: "Local AI runtime".to_owned(),
                    size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                    kind: WizardDownloadKind::Model(m),
                    status: WizardDownloadStatus::Queued,
                });
            }
            if want_trans && !hanstat::models::TRANSLATION_LLM.is_cached() {
                let m = &hanstat::models::TRANSLATION_LLM;
                out.push(WizardDownloadItem {
                    title: m.title.to_owned(),
                    subtitle: "Offline translation model".to_owned(),
                    size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                    kind: WizardDownloadKind::Model(m),
                    status: WizardDownloadStatus::Queued,
                });
            }
            if want_style && !hanstat::models::STYLE_LLM.is_cached() {
                let m = &hanstat::models::STYLE_LLM;
                out.push(WizardDownloadItem {
                    title: m.title.to_owned(),
                    subtitle: "Writing-style AI model".to_owned(),
                    size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                    kind: WizardDownloadKind::Model(m),
                    status: WizardDownloadStatus::Queued,
                });
            }
            if (want_tts || want_design) && !hanstat::models::QWEN_TTS.is_cached() {
                let m = &hanstat::models::QWEN_TTS;
                out.push(WizardDownloadItem {
                    title: m.title.to_owned(),
                    subtitle: "Local TTS server runtime".to_owned(),
                    size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                    kind: WizardDownloadKind::Model(m),
                    status: WizardDownloadStatus::Queued,
                });
            }
            if want_tts && !hanstat::models::QWEN_TTS_MODEL.is_cached() {
                let m = &hanstat::models::QWEN_TTS_MODEL;
                out.push(WizardDownloadItem {
                    title: m.title.to_owned(),
                    subtitle: "Local read-aloud voices".to_owned(),
                    size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                    kind: WizardDownloadKind::Model(m),
                    status: WizardDownloadStatus::Queued,
                });
            }
            if want_design {
                if !want_tts && !hanstat::models::QWEN_TTS_CODEC.is_cached() {
                    let m = &hanstat::models::QWEN_TTS_CODEC;
                    out.push(WizardDownloadItem {
                        title: m.title.to_owned(),
                        subtitle: "Local TTS audio tokenizer".to_owned(),
                        size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                        kind: WizardDownloadKind::Model(m),
                        status: WizardDownloadStatus::Queued,
                    });
                }
                if !hanstat::models::QWEN_TTS_DESIGN.is_cached() {
                    let m = &hanstat::models::QWEN_TTS_DESIGN;
                    out.push(WizardDownloadItem {
                        title: m.title.to_owned(),
                        subtitle: "Custom voice design models".to_owned(),
                        size_mb: Some(m.total_bytes() as f64 / 1_000_000.0),
                        kind: WizardDownloadKind::Model(m),
                        status: WizardDownloadStatus::Queued,
                    });
                }
            }
        }
        out
    }

    pub fn queued_summary(&self, installed_dict_titles: &[String]) -> (usize, f64) {
        let q = self.build_download_queue(installed_dict_titles);
        let mb: f64 = q.iter().filter_map(|i| i.size_mb).sum();
        (q.len(), mb)
    }

    pub fn step_index(&self) -> usize {
        let steps = self.steps();
        steps.iter().position(|&s| s == self.step).unwrap_or(0)
    }

    pub fn can_go_back(&self) -> bool {
        self.step_index() > 0 && !self.downloads_started
    }

    pub fn go_back(&mut self) {
        let steps = self.steps();
        let idx = self.step_index();
        if idx > 0 {
            self.step = steps[idx - 1];
        }
    }

    pub fn go_next(&mut self) {
        let steps = self.steps();
        let idx = self.step_index();
        if idx + 1 < steps.len() {
            self.step = steps[idx + 1];
        }
    }
}

fn primary_starter_dict(lang: Lang) -> Option<&'static hanstat_dict::defaults::DefaultDict> {
    let want_id = match lang {
        Lang::Zh => "cc-cedict",
        Lang::Ko => "krdict-en",
        Lang::Ja => "jitendex",
        Lang::En => "wty-en-en",
        Lang::De => "wty-de-en",
        Lang::Fr => "wty-fr-en",
        Lang::Es => "wty-es-en",
    };
    hanstat_dict::defaults::ALL.iter().find(|d| d.id == want_id)
}

fn signature_font_for(lang: Lang) -> &'static FontDownloadSpec {
    match lang {
        Lang::Zh => &LXGW_WENKAI_SCREEN,
        Lang::Ja => &SHIPPORI_MINCHO,
        Lang::Ko => &NANUM_MYEONGJO,
        Lang::En | Lang::De | Lang::Fr | Lang::Es => &LITERATA,
    }
}

fn is_dict_installed(
    spec: &hanstat_dict::defaults::DefaultDict,
    installed_titles: &[String],
) -> bool {
    installed_titles
        .iter()
        .any(|t| spec.match_tokens.iter().any(|tok| t.contains(tok)))
}

fn lang_tagline(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "HSK · TOCFL · LTP / Jieba",
        Lang::Ko => "NIKL · Kiwi morphology",
        Lang::Ja => "JLPT · Sudachi & furigana",
        Lang::En => "CEFR · Built-in analyser",
        Lang::De => "CEFR · Built-in analyser",
        Lang::Fr => "CEFR · Built-in analyser",
        Lang::Es => "CEFR · Built-in analyser",
    }
}

fn script_group_for_font(spec: &FontDownloadSpec) -> &'static str {
    match spec.lang {
        Lang::Zh => "Chinese",
        Lang::Ja => "Japanese",
        Lang::Ko => "Korean",
        _ => "Latin (EN / DE / FR / ES)",
    }
}

fn font_matches_langs(spec: &FontDownloadSpec, langs: &[Lang]) -> bool {
    if spec.lang.is_latin() {
        langs.iter().any(|l| l.is_latin())
    } else {
        langs.contains(&spec.lang)
    }
}

/// Render the centered KDE HIG Kirigami Assistant Setup Wizard modal.
pub fn render_wizard_modal(app: &mut YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let installed_dict_titles: Vec<String> = app
        .dict_engine
        .installed_dict_titles()
        .into_iter()
        .map(|t| t.to_lowercase())
        .collect();
    let steps = app.wizard.steps();
    let cur_step = app.wizard.step;
    let cur_idx = app.wizard.step_index();
    let (queued_n, queued_mb) = app.wizard.queued_summary(&installed_dict_titles);
    let mode_title = match &app.wizard.mode {
        WizardMode::FirstRun => "First-run setup".to_owned(),
        WizardMode::Rerun => "Setup wizard".to_owned(),
        WizardMode::AddLanguages(ls) => {
            let names: Vec<&str> = ls.iter().map(|l| l.name()).collect();
            format!("Set up {}", names.join(" & "))
        }
    };

    // Left vertical Kirigami Assistant rail
    let mut rail = div()
        .w(th.sz(216.0))
        .flex_none()
        .h_full()
        .bg(th.mantle)
        .border_r_1()
        .border_color(th.hairline)
        .p(px(14.0))
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(12.0));

    let mut step_list = div()
        .id("wiz-rail-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .px(px(8.0))
                .pb(px(10.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .font_family(SharedString::from(FONT_LITERARY))
                        .text_size(th.sz(19.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.mauve_ink)
                        .child("夜读"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(th.sz(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.subtext1)
                        .truncate()
                        .child(mode_title.clone()),
                ),
        );

    for (i, &st) in steps.iter().enumerate() {
        let active = st == cur_step;
        let done = i < cur_idx;
        let clickable = !app.wizard.downloads_started
            && (i <= cur_idx || !app.wizard.selected_langs.is_empty());
        let bg = if active {
            with_alpha(th.mauve, if th.dark { 0.17 } else { 0.12 })
        } else {
            with_alpha(th.surface0, 0.0)
        };
        let fg = if active {
            th.mauve_ink
        } else if done {
            th.text
        } else {
            th.subtext1
        };
        let ic = if done { Icon::CheckCircle } else { st.icon() };
        let ic_col = if active {
            th.mauve_ink
        } else if done {
            th.green_ink
        } else {
            th.muted
        };
        let hover_bg = th.hover_fill;
        let step_icon_el = if !done && st == WizardStep::AnkiAndSync {
            anki_icon(14.5, ic_col)
        } else {
            icon(ic, 14.5, active || done, ic_col)
        };
        let mut row = div()
            .id(("wiz-rail", i))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(9.0))
            .child(step_icon_el)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(th.sz(12.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(fg)
                    .child(st.label()),
            );
        if clickable && !active {
            row = row
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.wizard.step = st;
                    cx.notify();
                }));
        }
        step_list = step_list.child(row);
    }

    // Bottom rail download summary chip
    let queue_badge = div()
        .rounded(px(9.0))
        .bg(th.base)
        .border_1()
        .border_color(th.hairline)
        .px(px(10.0))
        .py(px(8.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(kicker("DOWNLOAD QUEUE", th.muted))
        .child(
            div()
                .text_size(th.sz(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if queued_n > 0 { th.text } else { th.muted })
                .child(if queued_n == 0 {
                    "No downloads selected".to_owned()
                } else if queued_mb > 0.5 {
                    format!(
                        "{queued_n} {} · ~{}",
                        if queued_n == 1 { "item" } else { "items" },
                        format_size_mb(queued_mb)
                    )
                } else {
                    format!(
                        "{queued_n} {} selected",
                        if queued_n == 1 { "item" } else { "items" }
                    )
                }),
        );

    rail = rail.child(step_list).child(queue_badge);

    // Right content pane
    let step_body = match cur_step {
        WizardStep::Welcome => render_step_welcome(app, th, cx),
        WizardStep::Languages => render_step_languages(app, &installed_dict_titles, th, cx),
        WizardStep::Models => render_step_models(app, th, cx),
        WizardStep::Dictionaries => render_step_dictionaries(app, &installed_dict_titles, th, cx),
        WizardStep::Fonts => render_step_fonts(app, th, cx),
        WizardStep::AiAndTts => render_step_ai_and_tts(app, th, cx),
        WizardStep::Vocabulary => render_step_vocabulary(app, th, cx),
        WizardStep::AnkiAndSync => render_step_anki_and_sync(app, th, cx),
        WizardStep::Personalize => render_step_personalize(app, th, cx),
        WizardStep::Finish => render_step_finish(app, &installed_dict_titles, th, cx),
    };

    let footer = render_wizard_footer(app, &installed_dict_titles, th, cx);

    let mut right = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .bg(th.base);

    // Subtle close X on Rerun / AddLanguages (FirstRun uses Skip setup in footer)
    if !matches!(app.wizard.mode, WizardMode::FirstRun) && !app.wizard.downloads_started {
        right = right.child(
            div()
                .px(px(24.0))
                .pt(px(14.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .text_color(th.muted)
                        .child(format!("Step {} of {}", cur_idx + 1, steps.len())),
                )
                .child(
                    button(
                        "wiz-close-x",
                        "",
                        Some(Icon::X),
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .w(th.sz(28.0))
                    .h(th.sz(28.0))
                    .px(px(0.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_setup_wizard(false, Some(window), cx);
                    })),
                ),
        );
    } else {
        right = right.child(
            div()
                .px(px(24.0))
                .pt(px(14.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .text_color(th.muted)
                        .child(format!("Step {} of {}", cur_idx + 1, steps.len())),
                ),
        );
    }

    right = right
        .child(
            div()
                .id("wizard-content-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .overflow_y_scroll()
                .px(px(28.0))
                .py(px(16.0))
                .child(div().w_full().min_w_0().child(step_body)),
        )
        .child(divider_h(th))
        .child(footer);

    div()
        .w(th.sz(920.0))
        .max_w_full()
        .h(th.sz(650.0))
        .max_h_full()
        .rounded(px(14.0))
        .bg(th.base)
        .border_1()
        .border_color(th.card_border)
        .shadow(th.popover_shadow())
        .overflow_hidden()
        .flex()
        .child(rail)
        .child(right)
}

fn step_header(
    kicker_txt: &'static str,
    title: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    th: &YeduTheme,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pb(px(12.0))
        .child(kicker(kicker_txt, th.mauve_ink))
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(th.sz(21.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child(title.into()),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(th.sz(13.0))
                .text_color(th.subtext1)
                .child(sub.into()),
        )
}

fn render_step_welcome(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let preview = mascot::preview_image(app.store.settings.mascot_design, th.dark);

    let mut hero = card(th)
        .w_full()
        .min_w_0()
        .p(px(22.0))
        .flex()
        .items_center()
        .gap(px(20.0));
    if let Some(rimg) = preview {
        hero = hero.child(
            div()
                .w(px(86.0))
                .h(px(94.0))
                .rounded(px(12.0))
                .bg(with_alpha(th.mauve, if th.dark { 0.12 } else { 0.08 }))
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .child(
                    img(rimg)
                        .w(px(70.0))
                        .h(px(78.0))
                        .object_fit(ObjectFit::Contain),
                ),
        );
    }
    hero = hero.child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(SharedString::from(FONT_LITERARY))
                            .text_size(th.sz(26.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .child("夜读"),
                    )
                    .child(
                        div()
                            .text_size(th.sz(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.muted)
                            .child("Yedu"),
                    ),
            )
            .child(
                div()
                    .text_size(th.sz(13.5))
                    .text_color(th.subtext1)
                    .child("A quiet ebook reader and vocabulary studio for language learners. Nothing downloads without your say-so — let’s tailor 夜读 to the languages you read."),
            ),
    );

    let theme_row = card(th)
        .w_full()
        .min_w_0()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(th.sz(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child("Appearance"),
                )
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("System follows your device’s light or dark mode."),
                ),
        )
        .child(super::modals::appearance_picker(app, th, false, cx));

    let db_conn = is_dropbox_connected();
    let sync_card = card(th)
        .w_full()
        .min_w_0()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(th.sz(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child("Already using 夜读 on another device?"),
                        )
                        .child(
                            div()
                                .text_size(th.sz(12.0))
                                .text_color(th.muted)
                                .child("Sign in to Dropbox or pair with Android over Wi-Fi to bring over your library, vocabulary, and studied languages first."),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    button(
                        "wiz-welcome-dropbox",
                        if db_conn {
                            "Dropbox connected ✓"
                        } else {
                            "Sync with Dropbox…"
                        },
                        Some(Icon::Globe),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.modal_return = Some(ActiveModal::SetupWizard);
                        this.open_sync_modal(SyncTab::Dropbox, cx);
                    })),
                )
                .child(
                    button(
                        "wiz-welcome-lan",
                        "Pair with Android (LAN)…",
                        Some(Icon::ArrowSquareIn),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.modal_return = Some(ActiveModal::SetupWizard);
                        this.open_sync_modal(SyncTab::AndroidLan, cx);
                    })),
                ),
        );

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(hero)
        .child(theme_row)
        .child(sync_card)
}

fn render_step_languages(
    app: &YeduApp,
    installed_dict_titles: &[String],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut grid = div().w_full().min_w_0().flex().flex_wrap().gap(px(10.0));
    let installed_clone = installed_dict_titles.to_vec();
    for &lang in &Lang::ALL {
        let selected = app.wizard.selected_langs.contains(&lang);
        let spec = lang.spec();
        let installed_c = installed_clone.clone();
        grid = grid.child(
            choice_card(("wiz-lang", lang as usize), selected, th)
                .w(th.sz(196.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(pos) = this.wizard.selected_langs.iter().position(|&l| l == lang) {
                        this.wizard.selected_langs.remove(pos);
                    } else {
                        this.wizard.selected_langs.push(lang);
                    }
                    this.wizard.seed_recommended_selections(&installed_c);
                    cx.notify();
                }))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(th.sz(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if selected { th.mauve_ink } else { th.text })
                                .child(spec.native),
                        )
                        .child(if selected {
                            icon(Icon::CheckCircle, 16.0, true, th.mauve_ink)
                        } else {
                            icon(Icon::Square, 15.0, false, th.muted)
                        }),
                )
                .child(
                    div()
                        .text_size(th.sz(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(spec.name),
                )
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .text_color(th.muted)
                        .child(lang_tagline(lang)),
                ),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(step_header(
            "LANGUAGES",
            "Which languages are you studying?",
            "Pick one or more. Your pickers, starter dictionaries, and fonts will prioritize these languages — and if you add a book in another language later, 夜读 will help you set it up then.",
            th,
        ))
        .child(grid)
}

#[allow(clippy::too_many_arguments)]
fn consent_cards(
    id_prefix: &'static str,
    consent: DownloadConsent,
    yes_title: impl Into<SharedString>,
    yes_sub: impl Into<SharedString>,
    no_title: impl Into<SharedString>,
    no_sub: impl Into<SharedString>,
    on_yes: impl Fn(&mut YeduApp, &mut Context<YeduApp>) + 'static,
    on_no: impl Fn(&mut YeduApp, &mut Context<YeduApp>) + 'static,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let yes_sel = consent == DownloadConsent::Yes;
    let no_sel = consent == DownloadConsent::No;
    div()
        .w_full()
        .min_w_0()
        .flex()
        .gap(px(10.0))
        .child(
            choice_card((id_prefix, 0usize), yes_sel, th)
                .flex_1()
                .min_w_0()
                .flex()
                .items_start()
                .gap(px(10.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_yes(this, cx);
                }))
                .child(div().pt(px(2.0)).flex_none().child(icon(
                    if yes_sel {
                        Icon::CheckCircle
                    } else {
                        Icon::Download
                    },
                    17.0,
                    yes_sel,
                    if yes_sel { th.mauve_ink } else { th.muted },
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(th.sz(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(yes_title.into()),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(th.sz(12.0))
                                .text_color(th.muted)
                                .child(yes_sub.into()),
                        ),
                ),
        )
        .child(
            choice_card((id_prefix, 1usize), no_sel, th)
                .flex_1()
                .min_w_0()
                .flex()
                .items_start()
                .gap(px(10.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_no(this, cx);
                }))
                .child(div().pt(px(2.0)).flex_none().child(icon(
                    if no_sel {
                        Icon::CheckCircle
                    } else {
                        Icon::Minus
                    },
                    17.0,
                    no_sel,
                    if no_sel { th.mauve_ink } else { th.muted },
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(th.sz(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(no_title.into()),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(th.sz(12.0))
                                .text_color(th.muted)
                                .child(no_sub.into()),
                        ),
                ),
        )
}

fn render_step_models(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let langs = app.wizard.active_langs();
    let relevant_models: Vec<(Lang, &'static hanstat::models::Model)> = langs
        .iter()
        .filter_map(|&l| hanstat::models::analysis_model_for(l).map(|m| (l, m)))
        .collect();
    let european_langs: Vec<&str> = langs
        .iter()
        .filter(|l| l.is_latin())
        .map(|l| l.name())
        .collect();

    let mut col = div().w_full().min_w_0().flex().flex_col().gap(px(14.0)).child(step_header(
        "ANALYSIS MODELS",
        "Download language analysis models?",
        "Analysis models give accurate word segmentation, lemmas, and furigana for East Asian scripts. Everything is verified by SHA-256 and never downloads automatically.",
        th,
    ));

    if !european_langs.is_empty() {
        col = col.child(inline_banner(
            Icon::CheckCircle,
            th.green,
            th.green_ink,
            format!("Built-in analysers ready for {}", european_langs.join(", ")),
            "English, German, French, and Spanish morphological analysers are bundled directly inside 夜读 — no downloads required.",
            None,
            th,
        ));
    }

    if relevant_models.is_empty() {
        return col.child(
            div()
                .w_full()
                .min_w_0()
                .text_size(th.sz(12.5))
                .text_color(th.muted)
                .child("No extra language analysis models are needed for your selected languages. You can configure optional offline translation, writing-style, and local read-aloud models in the AI & Read-aloud step."),
        );
    }

    let missing_mb: f64 = relevant_models
        .iter()
        .filter(|(_, m)| !m.is_cached())
        .map(|(_, m)| m.total_bytes() as f64 / 1_000_000.0)
        .sum();
    let missing_count = relevant_models
        .iter()
        .filter(|(_, m)| !m.is_cached())
        .count();

    if missing_count == 0 {
        return col.child(inline_banner(
            Icon::CheckCircle,
            th.green,
            th.green_ink,
            "All analysis models for your languages are already downloaded",
            "You're ready for full accuracy right away.",
            None,
            th,
        ));
    }

    col = col.child(consent_cards(
        "wiz-models-consent",
        app.wizard.models_consent,
        "Yes, choose models to download",
        format!(
            "{missing_count} {} available (~{missing_mb:.0} MB total)",
            if missing_count == 1 {
                "model"
            } else {
                "models"
            }
        ),
        "No, use built-in fallback for now",
        "Stay offline — you can download any model later with one click",
        |this, cx| {
            this.wizard.models_consent = DownloadConsent::Yes;
            cx.notify();
        },
        |this, cx| {
            this.wizard.models_consent = DownloadConsent::No;
            cx.notify();
        },
        th,
        cx,
    ));

    if app.wizard.models_consent == DownloadConsent::Yes {
        let all_ids: Vec<&'static str> = relevant_models
            .iter()
            .filter(|(_, m)| !m.is_cached())
            .map(|(_, m)| m.id)
            .collect();
        let all_ids_c = all_ids.clone();
        let mut list = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker("SELECT MODELS", th.muted))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                button(
                                    "wiz-mod-all",
                                    "Select all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.wizard.selected_model_ids = all_ids_c.clone();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "wiz-mod-none",
                                    "Clear all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.wizard.selected_model_ids.clear();
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );

        for (mi, (lang, model)) in relevant_models.into_iter().enumerate() {
            let cached = model.is_cached();
            let checked = cached || app.wizard.selected_model_ids.contains(&model.id);
            let mb = model.total_bytes() as f64 / 1_000_000.0;
            let mid = model.id;
            let mut row = choice_card(("wiz-model", mi), checked, th)
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap(px(10.0))
                        .child(div().pt(px(2.0)).flex_none().child(icon(
                            if checked {
                                Icon::CheckCircle
                            } else {
                                Icon::Square
                            },
                            16.0,
                            checked,
                            if cached {
                                th.green_ink
                            } else if checked {
                                th.mauve_ink
                            } else {
                                th.muted
                            },
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(th.sz(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(th.text)
                                                .child(model.title),
                                        )
                                        .child(pill_badge(
                                            lang.name(),
                                            th.blue,
                                            th.blue_ink,
                                            th.dark,
                                        )),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.subtext1)
                                        .child(model.description),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_size(th.sz(11.0))
                                        .text_color(th.muted)
                                        .child(model.licence),
                                ),
                        ),
                )
                .child(div().flex_none().child(if cached {
                    pill_badge("Installed", th.green, th.green_ink, th.dark)
                } else {
                    pill_badge(format!("{mb:.0} MB"), th.surface2, th.subtext1, th.dark)
                }));
            if !cached {
                row = row.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(pos) = this
                        .wizard
                        .selected_model_ids
                        .iter()
                        .position(|&id| id == mid)
                    {
                        this.wizard.selected_model_ids.remove(pos);
                    } else {
                        this.wizard.selected_model_ids.push(mid);
                    }
                    cx.notify();
                }));
            }
            list = list.child(row);
        }
        col = col.child(list);
    }

    col
}

fn render_step_dictionaries(
    app: &YeduApp,
    installed_dict_titles: &[String],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let langs = app.wizard.active_langs();
    let primary_specs: Vec<&hanstat_dict::defaults::DefaultDict> = hanstat_dict::defaults::ALL
        .iter()
        .filter(|d| langs.contains(&d.lang))
        .collect();
    let other_specs: Vec<&hanstat_dict::defaults::DefaultDict> = hanstat_dict::defaults::ALL
        .iter()
        .filter(|d| !langs.contains(&d.lang))
        .collect();

    let mut col = div().w_full().min_w_0().flex().flex_col().gap(px(14.0)).child(step_header(
        "POPUP DICTIONARIES",
        "Download starter Yomitan dictionaries?",
        "Shift-hover any word in the Reader for instant lookups, readings, and Anki card creation. You can also import any custom Yomitan .zip dictionary later in Settings.",
        th,
    ));

    let avail_count = primary_specs
        .iter()
        .filter(|d| !is_dict_installed(d, installed_dict_titles))
        .count();

    col = col.child(consent_cards(
        "wiz-dicts-consent",
        app.wizard.dicts_consent,
        "Yes, choose starter dictionaries",
        format!(
            "{avail_count} open-source starter {} available for your languages",
            if avail_count == 1 {
                "dictionary"
            } else {
                "dictionaries"
            }
        ),
        "No, I'll import my own later",
        "Skip downloads — import custom Yomitan ZIPs anytime in Settings",
        |this, cx| {
            this.wizard.dicts_consent = DownloadConsent::Yes;
            cx.notify();
        },
        |this, cx| {
            this.wizard.dicts_consent = DownloadConsent::No;
            cx.notify();
        },
        th,
        cx,
    ));

    if app.wizard.dicts_consent == DownloadConsent::Yes {
        let all_primary_ids: Vec<&'static str> = primary_specs
            .iter()
            .filter(|d| !is_dict_installed(d, installed_dict_titles))
            .map(|d| d.id)
            .collect();
        let all_c = all_primary_ids.clone();
        let mut list = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker("FOR YOUR LANGUAGES", th.muted))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                button(
                                    "wiz-dict-all",
                                    "Select all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.wizard.selected_dict_ids = all_c.clone();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "wiz-dict-none",
                                    "Clear all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.wizard.selected_dict_ids.clear();
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );

        for spec in primary_specs {
            list = list.child(render_dict_choice_row(
                app,
                spec,
                installed_dict_titles,
                th,
                cx,
            ));
        }

        if !other_specs.is_empty() && !matches!(app.wizard.mode, WizardMode::AddLanguages(_)) {
            let show_all = app.wizard.show_all_dicts;
            list = list.child(
                button(
                    "wiz-dict-toggle-other",
                    if show_all {
                        "Hide other languages ▴"
                    } else {
                        "Show dictionaries for other languages ▾"
                    },
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.wizard.show_all_dicts = !this.wizard.show_all_dicts;
                    cx.notify();
                })),
            );
            if show_all {
                for spec in other_specs {
                    list = list.child(render_dict_choice_row(
                        app,
                        spec,
                        installed_dict_titles,
                        th,
                        cx,
                    ));
                }
            }
        }
        col = col.child(list);
    }

    col
}

fn render_dict_choice_row(
    app: &YeduApp,
    spec: &'static hanstat_dict::defaults::DefaultDict,
    installed_dict_titles: &[String],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let installed = is_dict_installed(spec, installed_dict_titles);
    let checked = installed || app.wizard.selected_dict_ids.contains(&spec.id);
    let did = spec.id;
    let dict_idx = hanstat_dict::defaults::ALL
        .iter()
        .position(|d| d.id == did)
        .unwrap_or(0);
    let mut row = choice_card(("wiz-dict", dict_idx), checked, th)
        .w_full()
        .py(px(9.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(icon(
                    if checked {
                        Icon::CheckCircle
                    } else {
                        Icon::Square
                    },
                    15.5,
                    checked,
                    if installed {
                        th.green_ink
                    } else if checked {
                        th.mauve_ink
                    } else {
                        th.muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(th.sz(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(spec.title),
                                )
                                .child(pill_badge(spec.lang.name(), th.blue, th.blue_ink, th.dark)),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(th.sz(11.5))
                                .text_color(th.muted)
                                .truncate()
                                .child(spec.subtitle),
                        ),
                ),
        )
        .when(installed, |d| {
            d.child(div().flex_none().child(pill_badge(
                "Installed",
                th.green,
                th.green_ink,
                th.dark,
            )))
        });

    if !installed {
        row = row.on_click(cx.listener(move |this, _, _, cx| {
            if let Some(pos) = this
                .wizard
                .selected_dict_ids
                .iter()
                .position(|&id| id == did)
            {
                this.wizard.selected_dict_ids.remove(pos);
            } else {
                this.wizard.selected_dict_ids.push(did);
            }
            cx.notify();
        }));
    }
    row
}

fn render_step_fonts(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let langs = app.wizard.active_langs();
    let matching: Vec<&'static FontDownloadSpec> = FONT_DOWNLOADS
        .iter()
        .filter(|f| font_matches_langs(f, langs))
        .collect();
    let others: Vec<&'static FontDownloadSpec> = FONT_DOWNLOADS
        .iter()
        .filter(|f| !font_matches_langs(f, langs))
        .collect();

    let mut col = div().w_full().min_w_0().flex().flex_col().gap(px(14.0)).child(step_header(
        "READER TYPOGRAPHY",
        "Download curated reading fonts?",
        "Every font is open-source, SHA-256 verified, and tuned for long reading sessions. You can also use any font already installed on your system.",
        th,
    ));

    col = col.child(consent_cards(
        "wiz-fonts-consent",
        app.wizard.fonts_consent,
        "Yes, choose reading fonts",
        format!(
            "{} curated fonts available for your scripts",
            matching.len()
        ),
        "No, use system fonts",
        "Skip font downloads — add or change fonts anytime in Aa",
        |this, cx| {
            this.wizard.fonts_consent = DownloadConsent::Yes;
            cx.notify();
        },
        |this, cx| {
            this.wizard.fonts_consent = DownloadConsent::No;
            cx.notify();
        },
        th,
        cx,
    ));

    if app.wizard.fonts_consent == DownloadConsent::Yes {
        let all_ids: Vec<&'static str> = matching
            .iter()
            .filter(|f| !hanstat::models::by_id(f.model.id).is_some_and(|m| m.is_cached()))
            .map(|f| f.model.id)
            .collect();
        let all_c = all_ids.clone();
        let mut list = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker("CURATED FONTS FOR YOUR SCRIPTS", th.muted))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                button(
                                    "wiz-font-all",
                                    "Select all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.wizard.selected_font_ids = all_c.clone();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "wiz-font-none",
                                    "Clear all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.wizard.selected_font_ids.clear();
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );

        let mut last_group = "";
        for spec in matching {
            let grp = script_group_for_font(spec);
            if grp != last_group {
                last_group = grp;
                list = list.child(div().pt(px(4.0)).child(kicker(grp, th.subtext1)));
            }
            list = list.child(render_font_choice_row(app, spec, th, cx));
        }

        if !others.is_empty() && !matches!(app.wizard.mode, WizardMode::AddLanguages(_)) {
            let show_all = app.wizard.show_all_fonts;
            list = list.child(
                button(
                    "wiz-font-toggle-other",
                    if show_all {
                        "Hide other scripts ▴"
                    } else {
                        "Show fonts for other scripts ▾"
                    },
                    None,
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.wizard.show_all_fonts = !this.wizard.show_all_fonts;
                    cx.notify();
                })),
            );
            if show_all {
                for spec in others {
                    list = list.child(render_font_choice_row(app, spec, th, cx));
                }
            }
        }
        col = col.child(list);
    }

    col
}

fn wizard_font_preview(id: &'static str, dark: bool) -> Option<std::sync::Arc<gpui::RenderImage>> {
    use std::{collections::HashMap, sync::Arc};
    type Previews = HashMap<(&'static str, bool), Arc<gpui::RenderImage>>;
    thread_local! { static CACHE: std::cell::RefCell<Previews> = Default::default(); }
    const PNGS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/font_previews.rs"));
    CACHE.with_borrow_mut(|cache| {
        if let Some(img) = cache.get(&(id, dark)) {
            return Some(img.clone());
        }
        let (_, png) = PNGS.iter().find(|(key, _)| *key == id)?;
        let mut pixels = image::load_from_memory(png).ok()?.into_rgba8();
        for p in pixels.pixels_mut() {
            p.0[..3].fill(if dark { 255 } else { 0 });
        }
        let preview = crate::quote_export::rgba_to_render_image(pixels);
        cache.insert((id, dark), preview.clone());
        Some(preview)
    })
}

fn render_font_choice_row(
    app: &YeduApp,
    spec: &'static FontDownloadSpec,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let cached = hanstat::models::by_id(spec.model.id).is_some_and(|m| m.is_cached());
    let checked = cached || app.wizard.selected_font_ids.contains(&spec.model.id);
    let fid = spec.model.id;
    let font_idx = FONT_DOWNLOADS
        .iter()
        .position(|f| f.model.id == fid)
        .unwrap_or(0);
    let mb = spec.model.total_bytes() as f64 / 1_000_000.0;
    let mut row = choice_card(("wiz-font", font_idx), checked, th)
        .w_full()
        .py(px(9.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_start()
                .gap(px(10.0))
                .child(div().pt(px(2.0)).flex_none().child(icon(
                    if checked {
                        Icon::CheckCircle
                    } else {
                        Icon::Square
                    },
                    15.5,
                    checked,
                    if cached {
                        th.green_ink
                    } else if checked {
                        th.mauve_ink
                    } else {
                        th.muted
                    },
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(th.sz(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .truncate()
                                        .child(spec.label),
                                )
                                .child(pill_badge(
                                    if spec.serif { "Serif" } else { "Sans" },
                                    th.surface2,
                                    th.subtext1,
                                    th.dark,
                                )),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(th.sz(11.5))
                                .text_color(th.muted)
                                .child(spec.note)
                                .child(if let Some(preview) = wizard_font_preview(fid, th.dark) {
                                    img(preview)
                                        .w(px(215.))
                                        .h(px(26.))
                                        .object_fit(ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(th.sz(16.))
                                        .text_color(th.text)
                                        .font_family(SharedString::from(spec.family))
                                        .child(spec.sample)
                                        .into_any_element()
                                }),
                        ),
                ),
        )
        .child(div().flex_none().child(if cached {
            pill_badge("Installed", th.green, th.green_ink, th.dark)
        } else {
            pill_badge(format!("{mb:.1} MB"), th.surface2, th.subtext1, th.dark)
        }));

    if !cached {
        row = row.on_click(cx.listener(move |this, _, _, cx| {
            if let Some(pos) = this
                .wizard
                .selected_font_ids
                .iter()
                .position(|&id| id == fid)
            {
                this.wizard.selected_font_ids.remove(pos);
            } else {
                this.wizard.selected_font_ids.push(fid);
            }
            cx.notify();
        }));
    }
    row
}

fn render_step_ai_and_tts(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let available: Vec<AiFeature> = AiFeature::ALL
        .into_iter()
        .filter(|f| f.available())
        .collect();
    let missing: Vec<AiFeature> = available
        .iter()
        .copied()
        .filter(|f| !f.is_installed())
        .collect();

    let mut col = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(step_header(
            "LOCAL AI & READ-ALOUD",
            "Download local translation, writing-style, or TTS models?",
            "Completely optional desktop AI models that run locally on your GPU or CPU (SHA-256 verified). These files are larger (1.4–4.4 GB), so nothing downloads unless you pick them here.",
            th,
        ));

    if missing.is_empty() {
        return col.child(inline_banner(
            Icon::CheckCircle,
            th.green,
            th.green_ink,
            "All local AI & read-aloud models are already downloaded",
            "Offline translation, writing-style ratings, and local Qwen3-TTS voices are ready to use.",
            None,
            th,
        ));
    }

    col = col.child(consent_cards(
        "wiz-ai-consent",
        app.wizard.ai_consent,
        "Yes, choose local AI & TTS models",
        format!(
            "{} optional {} available (1.4–4.4 GB each)",
            missing.len(),
            if missing.len() == 1 {
                "model"
            } else {
                "models"
            }
        ),
        "No, skip large models for now",
        "Keep disk usage light — download anytime in Settings → Storage",
        |this, cx| {
            this.wizard.ai_consent = DownloadConsent::Yes;
            cx.notify();
        },
        |this, cx| {
            this.wizard.ai_consent = DownloadConsent::No;
            cx.notify();
        },
        th,
        cx,
    ));

    if app.wizard.ai_consent == DownloadConsent::Yes {
        let missing_c = missing.clone();
        let mut list = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker("OPTIONAL DESKTOP MODELS", th.muted))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                button(
                                    "wiz-ai-all",
                                    "Select all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.wizard.selected_ai_features = missing_c.clone();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "wiz-ai-none",
                                    "Clear all",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.wizard.selected_ai_features.clear();
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );

        for (fi, feat) in available.into_iter().enumerate() {
            let installed = feat.is_installed();
            let checked = installed || app.wizard.selected_ai_features.contains(&feat);
            let mb = feat.download_mb();
            let mut row = choice_card(("wiz-ai", fi), checked, th)
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap(px(10.0))
                        .child(div().pt(px(2.0)).flex_none().child(icon(
                            if checked {
                                Icon::CheckCircle
                            } else {
                                Icon::Square
                            },
                            16.0,
                            checked,
                            if installed {
                                th.green_ink
                            } else if checked {
                                th.mauve_ink
                            } else {
                                th.muted
                            },
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(th.sz(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(th.text)
                                                .child(feat.title()),
                                        )
                                        .child(pill_badge(
                                            feat.badge(),
                                            th.blue,
                                            th.blue_ink,
                                            th.dark,
                                        )),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.subtext1)
                                        .child(feat.description()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_size(th.sz(11.0))
                                        .text_color(th.muted)
                                        .child(feat.licence()),
                                ),
                        ),
                )
                .child(div().flex_none().child(if installed {
                    pill_badge("Installed", th.green, th.green_ink, th.dark)
                } else {
                    pill_badge(format_size_mb(mb), th.surface2, th.subtext1, th.dark)
                }));
            if !installed {
                row = row.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(pos) = this
                        .wizard
                        .selected_ai_features
                        .iter()
                        .position(|&f| f == feat)
                    {
                        this.wizard.selected_ai_features.remove(pos);
                    } else {
                        this.wizard.selected_ai_features.push(feat);
                    }
                    cx.notify();
                }));
            }
            list = list.child(row);
        }
        col = col.child(list);
    }

    col
}

fn render_step_vocabulary(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let langs = app.wizard.active_langs();
    let active_lang = app
        .wizard
        .vocab_lang_tab
        .filter(|l| langs.contains(l))
        .or_else(|| langs.first().copied())
        .unwrap_or(Lang::Zh);

    let mut col = div().w_full().min_w_0().flex().flex_col().gap(px(14.0)).child(step_header(
        "KNOWN VOCABULARY",
        "Already know some vocabulary levels?",
        "Optionally mark standard curriculum bands you already know so book difficulty and coverage estimates start accurate. Skip if you're starting fresh or rely on Anki.",
        th,
    ));

    if langs.len() > 1 {
        let mut track = segmented_track(th).max_w_full().flex_wrap();
        for &l in langs {
            track = track.child(
                segmented_item(("wiz-vlang", l as usize), l.name(), l == active_lang, th).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.wizard.vocab_lang_tab = Some(l);
                        cx.notify();
                    }),
                ),
            );
        }
        col = col.child(track);
    }

    if active_lang.is_zh() {
        let mut hsk30 = div().flex().flex_wrap().gap(px(7.0));
        for &b in &known::BANDS {
            let on = app.store.known.band_on(b);
            let label = if b == 7 {
                "HSK 7–9".to_owned()
            } else {
                format!("HSK {b}")
            };
            hsk30 = hsk30.child(
                button(
                    ("wiz-hsk30", b as usize),
                    label,
                    None,
                    if on {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(30.0))
                .px(px(12.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = !this.store.known.band_on(b);
                    this.store.known.set_band(b, next);
                    let _ = this.store.known.save();
                    cx.notify();
                })),
            );
        }

        let mut hsk2 = div().flex().flex_wrap().gap(px(7.0));
        for &lvl in &known::HSK2_LEVELS {
            let on = app.store.known.hsk2_on(lvl);
            hsk2 = hsk2.child(
                button(
                    ("wiz-hsk2", lvl as usize),
                    format!("HSK 2.0 · {lvl}"),
                    None,
                    if on {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = !this.store.known.hsk2_on(lvl);
                    this.store.known.set_hsk2(lvl, next);
                    let _ = this.store.known.save();
                    cx.notify();
                })),
            );
        }

        let mut tocfl = div().flex().flex_wrap().gap(px(7.0));
        for &lvl in &known::TOCFL_LEVELS {
            let on = app.store.known.tocfl_on(lvl);
            tocfl = tocfl.child(
                button(
                    ("wiz-tocfl", lvl as usize),
                    known::tocfl_level_name(lvl),
                    None,
                    if on {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = !this.store.known.tocfl_on(lvl);
                    this.store.known.set_tocfl(lvl, next);
                    let _ = this.store.known.save();
                    cx.notify();
                })),
            );
        }

        col = col
            .child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(kicker("HSK 3.0 (2025 STANDARD)", th.subtext1))
                    .child(hsk30),
            )
            .child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(kicker("HSK 2.0 (2012) & TOCFL (2024)", th.subtext1))
                    .child(hsk2)
                    .child(tocfl),
            );
    } else {
        let levels: &[u8] = if active_lang.is_ja() {
            &[1, 2, 3, 4, 5]
        } else {
            &[1, 2, 3, 4, 5, 6]
        };
        let heading = if active_lang.is_ja() {
            "JLPT N5–N1 (UNOFFICIAL LISTS)"
        } else if active_lang.is_ko() {
            "KOREAN NIKL CURRICULUM LEVELS 1–6"
        } else {
            "CEFR A1–C2 BANDS"
        };
        let mut chips = div().flex().flex_wrap().gap(px(8.0));
        for &lvl in levels {
            let on = app
                .store
                .known
                .lang_words_or_empty(active_lang)
                .levels
                .contains(&lvl);
            let lbl = if active_lang.is_ja() {
                hanstat::japanese::level_name(lvl).to_owned()
            } else if active_lang.is_latin() {
                match lvl {
                    1 => "A1".to_owned(),
                    2 => "A2".to_owned(),
                    3 => "B1".to_owned(),
                    4 => "B2".to_owned(),
                    5 => "C1".to_owned(),
                    _ => "C2".to_owned(),
                }
            } else {
                format!("Level {lvl}")
            };
            chips = chips.child(
                button(
                    ("wiz-lvl", (active_lang as usize) * 16 + lvl as usize),
                    lbl,
                    None,
                    if on {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(30.0))
                .px(px(12.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(lw) = this.store.known.lang_words_mut(active_lang) {
                        if let Some(pos) = lw.levels.iter().position(|&x| x == lvl) {
                            lw.levels.remove(pos);
                        } else {
                            lw.levels.push(lvl);
                            lw.levels.sort_unstable();
                        }
                        let _ = this.store.known.save();
                        cx.notify();
                    }
                })),
            );
        }
        col = col.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker(heading, th.subtext1))
                .child(chips),
        );
    }

    col
}

fn render_step_anki_and_sync(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let anki_on = app.anki_info.is_some();
    let anki_connect_on = app.dict_engine.config.anki.enabled;
    let db_conn = is_dropbox_connected();
    let lan_peers = app
        .lan_server
        .as_ref()
        .map(|s| s.paired_peers().len())
        .unwrap_or(0);
    let add_lang_mode = matches!(app.wizard.mode, WizardMode::AddLanguages(_));

    let mut col = div().w_full().min_w_0().flex().flex_col().gap(px(14.0)).child(step_header(
        if add_lang_mode {
            "ANKI PROFILE"
        } else {
            "ANKI & SYNC"
        },
        if add_lang_mode {
            "Connect Anki for this language?"
        } else {
            "Connect Anki and cross-device sync?"
        },
        "Optional integrations — import your known Anki vocabulary, mine flashcards straight from the popup dictionary, or sync with 夜读 on Android.",
        th,
    ));

    let anki_btn_label = if anki_on || anki_connect_on {
        "Manage Anki settings…"
    } else {
        "Set up Anki…"
    };
    let anki_card = card(th)
        .w_full()
        .min_w_0()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(anki_icon(20.0, th.blue_ink))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(th.sz(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child("Anki & AnkiConnect"),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.muted)
                                        .child("Read your Anki collection for known-word coverage and create cards via AnkiConnect."),
                                ),
                        ),
                )
                .child(div().flex_none().child(if anki_on || anki_connect_on {
                    pill_badge("Connected", th.green, th.green_ink, th.dark)
                } else {
                    pill_badge("Optional", th.surface2, th.muted, th.dark)
                })),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    button(
                        "wiz-open-anki",
                        "",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .child(anki_icon(14.5, th.text))
                    .child(anki_btn_label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.modal_return = Some(ActiveModal::SetupWizard);
                        this.open_settings(SettingsPage::Anki, cx);
                    })),
                ),
        );

    col = col.child(anki_card);

    if !add_lang_mode {
        let sync_card = card(th)
            .w_full()
            .min_w_0()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(th.sz(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child("Cloud & Android Sync"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(th.sz(12.0))
                                    .text_color(th.muted)
                                    .child(format!(
                                        "Dropbox: {} · Android LAN: {} paired {}",
                                        if db_conn {
                                            "Connected"
                                        } else {
                                            "Not connected"
                                        },
                                        lan_peers,
                                        if lan_peers == 1 { "device" } else { "devices" }
                                    )),
                            ),
                    )
                    .child(div().flex_none().child(if db_conn || lan_peers > 0 {
                        pill_badge("Active", th.green, th.green_ink, th.dark)
                    } else {
                        pill_badge("Optional", th.surface2, th.muted, th.dark)
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        button(
                            "wiz-sync-db",
                            if db_conn {
                                "Manage Dropbox…"
                            } else {
                                "Connect Dropbox…"
                            },
                            Some(Icon::Globe),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.modal_return = Some(ActiveModal::SetupWizard);
                            this.open_sync_modal(SyncTab::Dropbox, cx);
                        })),
                    )
                    .child(
                        button(
                            "wiz-sync-lan",
                            "Pair with Android (LAN)…",
                            Some(Icon::ArrowSquareIn),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.modal_return = Some(ActiveModal::SetupWizard);
                            this.open_sync_modal(SyncTab::AndroidLan, cx);
                        })),
                    ),
            );
        col = col.child(sync_card);
    }

    col
}

fn render_step_personalize(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let cur_goal_mins = app.store.summary.goal.map(|g| g.minutes).unwrap_or(0);
    let cur_rtheme = app.reader_theme_id.as_str();
    let mascot_on = app.store.settings.mascot;
    let selected_design = app.store.settings.mascot_design;
    let langs = app.wizard.active_langs();
    let mascot_lang = app
        .wizard
        .mascot_lang_tab
        .filter(|l| langs.contains(l))
        .or_else(|| langs.first().copied())
        .unwrap_or(Lang::Zh);

    // Curated reader theme swatches (published palettes untouched)
    let featured_ids = [
        "yedu-day",
        "yedu-night",
        "paper",
        "ecru",
        "solarized-light",
        "catppuccin-latte",
        "catppuccin-frappe",
        "catppuccin-macchiato",
        "catppuccin-mocha",
        "rose-pine",
        "nord",
        "tokyo-night",
        "black",
    ];
    let follow = app.reader_prefs.follow_app_theme;
    let mut swatches = div().flex().flex_wrap().gap(px(8.0)).child(
        button(
            "wizard-follow-app",
            "Follow app",
            None,
            if follow {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            },
            false,
            th,
        )
        .on_click(cx.listener(|app, _, _, cx| {
            app.reader_prefs.follow_app_theme = true;
            app.save_reader_prefs();
            cx.notify();
        })),
    );
    for (ti, tid) in featured_ids.into_iter().enumerate() {
        if let Some(t) = reader_theme::reader_theme_by_id_opt(tid) {
            let active = !follow && cur_rtheme == tid;
            let page_col = gpui::rgb(t.page);
            let ink_col = gpui::rgb(t.ink);
            let tid_owned = tid.to_owned();
            swatches = swatches.child(
                div()
                    .id(("wiz-rtheme", ti))
                    .px(px(11.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(page_col)
                    .border_2()
                    .border_color(if active { th.mauve } else { th.card_border })
                    .cursor(CursorStyle::PointingHand)
                    .text_size(th.sz(12.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(ink_col)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.reader_prefs.follow_app_theme = false;
                        this.reader_theme_id = tid_owned.clone();
                        this.save_reader_prefs();
                        cx.notify();
                    }))
                    .child(t.name),
            );
        }
    }

    // Daily goal pills
    let mut goal_row = div().flex().flex_wrap().gap(px(8.0));
    for mins in [0u32, 15, 25, 30, 45, 60] {
        let on = cur_goal_mins == mins;
        let lbl = if mins == 0 {
            "No goal".to_owned()
        } else {
            format!("{mins} min / day")
        };
        goal_row = goal_row.child(
            button(
                ("wiz-goal", mins as usize),
                lbl,
                None,
                if on {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(30.0))
            .px(px(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                let chars = this.store.summary.goal.map(|g| g.chars).unwrap_or(0);
                this.store.set_daily_goal(mins, chars);
                cx.notify();
            })),
        );
    }

    // Mascot picker
    let mut mascot_card = card(th)
        .w_full()
        .min_w_0()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(th.sz(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child("Reading companion mascot"),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(th.sz(12.0))
                                .text_color(th.muted)
                                .child("A quiet pixel-art companion that cheers when you hit your daily goal"),
                        ),
                )
                .child(
                    div().flex_none().child(
                        toggle_switch("wiz-mascot-toggle", mascot_on, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.store.settings.mascot = !this.store.settings.mascot;
                                let _ = this.store.settings.save();
                                cx.notify();
                            },
                        )),
                    ),
                ),
        );

    if mascot_on {
        if langs.len() > 1 {
            let mut mtrack = segmented_track(th).max_w_full().flex_wrap();
            for &l in langs {
                mtrack = mtrack.child(
                    segmented_item(("wiz-mlang", l as usize), l.name(), l == mascot_lang, th)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.wizard.mascot_lang_tab = Some(l);
                            cx.notify();
                        })),
                );
            }
            mascot_card = mascot_card.child(mtrack);
        }
        let mut designs = div().w_full().min_w_0().flex().flex_wrap().gap(px(8.0));
        for &d in MascotDesign::for_lang(mascot_lang) {
            let active = selected_design == d;
            let preview = mascot::preview_image(d, th.dark);
            designs = designs.child(
                choice_card(("wiz-mascot", d.number() as usize), active, th)
                    .w(th.sz(94.0))
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.store.settings.mascot_design = d;
                        let _ = this.store.settings.save();
                        cx.notify();
                    }))
                    .when_some(preview, |el, rimg| {
                        el.child(
                            img(rimg)
                                .w(px(56.0))
                                .h(px(62.0))
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_center()
                            .text_size(th.sz(11.0))
                            .text_color(if active { th.mauve_ink } else { th.subtext1 })
                            .truncate()
                            .child(d.label()),
                    ),
            );
        }
        mascot_card = mascot_card.child(designs);
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(step_header(
            "PERSONALIZE",
            "Make 夜读 feel like home",
            "Choose a default reader palette, daily reading goal, and optional companion.",
            th,
        ))
        .child(
            card(th)
                .w_full()
                .min_w_0()
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("READER PAGE THEME", th.subtext1))
                .child(swatches),
        )
        .child(
            card(th)
                .w_full()
                .min_w_0()
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("DAILY READING GOAL", th.subtext1))
                .child(goal_row),
        )
        .child(mascot_card)
}

fn render_step_finish(
    app: &YeduApp,
    installed_dict_titles: &[String],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let lang_names: Vec<&str> = app.wizard.selected_langs.iter().map(|l| l.name()).collect();
    let preview_items = if app.wizard.downloads_started {
        app.wizard.downloads.clone()
    } else {
        app.wizard.build_download_queue(installed_dict_titles)
    };

    let mut col = div().w_full().min_w_0().flex().flex_col().gap(px(14.0)).child(step_header(
        "READY",
        if app.wizard.downloads_finished {
            "All set — happy reading!"
        } else if app.wizard.downloads_started {
            "Downloading your selected assets…"
        } else {
            "Review & finish setup"
        },
        if preview_items.is_empty() {
            "Everything is ready with zero downloads required. You can download models, dictionaries, or fonts anytime in Settings."
        } else if app.wizard.downloads_started {
            "You can watch progress here or click Continue in background to start reading immediately."
        } else {
            "Review your selections below. Downloads begin only when you click Start downloads."
        },
        th,
    ));

    // Summary pills
    col = col.child(
        card(th)
            .w_full()
            .min_w_0()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(kicker("SUMMARY", th.muted))
            .child(
                div()
                    .text_size(th.sz(13.0))
                    .text_color(th.text)
                    .child(format!(
                        "Studied languages: {}",
                        if lang_names.is_empty() {
                            "All languages".to_owned()
                        } else {
                            lang_names.join(", ")
                        }
                    )),
            )
            .child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.subtext1)
                    .child(format!(
                        "Queued downloads: {} {} · Daily goal: {}",
                        preview_items.len(),
                        if preview_items.len() == 1 {
                            "item"
                        } else {
                            "items"
                        },
                        match app.store.summary.goal.map(|g| g.minutes).unwrap_or(0) {
                            0 => "Off".to_owned(),
                            m => format!("{m} min/day"),
                        }
                    )),
            ),
    );

    if !preview_items.is_empty() {
        let done_count = preview_items
            .iter()
            .filter(|i| matches!(i.status, WizardDownloadStatus::Done))
            .count();
        let mut qcard = card(th)
            .w_full()
            .min_w_0()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(kicker("DOWNLOAD QUEUE", th.muted))
                    .when(app.wizard.downloads_started, |d| {
                        d.child(
                            div()
                                .text_size(th.sz(11.5))
                                .text_color(th.subtext1)
                                .child(format!("{done_count} / {} complete", preview_items.len())),
                        )
                    }),
            );
        if app.wizard.downloads_started {
            let frac = done_count as f32 / preview_items.len().max(1) as f32;
            qcard = qcard.child(progress_bar(frac, 6.0, th.mauve, th.lavender, th));
        }
        for item in &preview_items {
            let (badge_txt, b_col, b_ink) = match &item.status {
                WizardDownloadStatus::Queued => (
                    item.size_mb
                        .map(format_size_mb)
                        .unwrap_or_else(|| "Queued".to_owned()),
                    th.surface2,
                    th.subtext1,
                ),
                WizardDownloadStatus::Downloading => {
                    ("Downloading…".to_owned(), th.blue, th.blue_ink)
                }
                WizardDownloadStatus::Done => ("Done".to_owned(), th.green, th.green_ink),
                WizardDownloadStatus::Failed(_) => ("Failed".to_owned(), th.red, th.red_ink),
            };
            let fail_msg = match &item.status {
                WizardDownloadStatus::Failed(e) => Some(e.clone()),
                _ => None,
            };
            qcard = qcard.child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(th.mantle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(th.sz(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .truncate()
                                    .child(item.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(if fail_msg.is_some() {
                                        th.red_ink
                                    } else {
                                        th.muted
                                    })
                                    .truncate()
                                    .child(fail_msg.unwrap_or_else(|| item.subtitle.clone())),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .child(pill_badge(badge_txt, b_col, b_ink, th.dark)),
                    ),
            );
        }
        let has_failures = preview_items
            .iter()
            .any(|i| matches!(i.status, WizardDownloadStatus::Failed(_)));
        if app.wizard.downloads_finished && has_failures {
            qcard = qcard.child(
                button(
                    "wiz-retry-failed",
                    "Retry failed downloads",
                    Some(Icon::ArrowClockwise),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.retry_failed_wizard_downloads(cx);
                })),
            );
        }
        col = col.child(qcard);
    }

    col
}

fn render_wizard_footer(
    app: &YeduApp,
    installed_dict_titles: &[String],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let step = app.wizard.step;
    let can_back = app.wizard.can_go_back();
    let (queued_n, queued_mb) = app.wizard.queued_summary(installed_dict_titles);

    let left = if can_back {
        button(
            "wiz-back",
            "Back",
            Some(Icon::ArrowLeft),
            ButtonVariant::Secondary,
            false,
            th,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.wizard.go_back();
            cx.notify();
        }))
        .into_any_element()
    } else {
        div().into_any_element()
    };

    let mut right_actions = div().flex().items_center().gap(px(8.0));

    if !app.wizard.downloads_started {
        let skip_lbl = match app.wizard.mode {
            WizardMode::FirstRun => "Skip setup",
            WizardMode::Rerun => "Close",
            WizardMode::AddLanguages(_) => "Skip for now",
        };
        right_actions = right_actions.child(
            button(
                "wiz-skip-all",
                skip_lbl,
                None,
                ButtonVariant::Ghost,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.dismiss_setup_wizard(false, Some(window), cx);
            })),
        );
    }

    let primary: AnyElement = match step {
        WizardStep::Welcome => button(
            "wiz-next",
            "Get started",
            Some(Icon::CaretRight),
            ButtonVariant::Primary,
            false,
            th,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.wizard.go_next();
            cx.notify();
        }))
        .into_any_element(),
        WizardStep::Languages => {
            let disabled = app.wizard.selected_langs.is_empty();
            button(
                "wiz-next",
                "Continue",
                Some(Icon::CaretRight),
                ButtonVariant::Primary,
                disabled,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.wizard.selected_langs.is_empty() {
                    this.wizard.go_next();
                    cx.notify();
                }
            }))
            .into_any_element()
        }
        WizardStep::Finish => {
            if app.wizard.downloads_finished || (queued_n == 0 && !app.wizard.downloads_started) {
                button(
                    "wiz-finish-done",
                    "Start reading",
                    Some(Icon::Check),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dismiss_setup_wizard(true, Some(window), cx);
                }))
                .into_any_element()
            } else if app.wizard.downloads_started {
                button(
                    "wiz-finish-bg",
                    "Continue in background",
                    Some(Icon::CaretRight),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dismiss_setup_wizard(true, Some(window), cx);
                }))
                .into_any_element()
            } else {
                let lbl = if queued_mb > 0.5 {
                    format!(
                        "Start downloads ({queued_n} · ~{})",
                        format_size_mb(queued_mb)
                    )
                } else {
                    format!("Start downloads ({queued_n})")
                };
                button(
                    "wiz-start-dl",
                    lbl,
                    Some(Icon::Download),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.start_wizard_downloads(cx);
                }))
                .into_any_element()
            }
        }
        _ => button(
            "wiz-next",
            "Continue",
            Some(Icon::CaretRight),
            ButtonVariant::Primary,
            false,
            th,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.wizard.go_next();
            cx.notify();
        }))
        .into_any_element(),
    };

    right_actions = right_actions.child(primary);

    div()
        .w_full()
        .min_w_0()
        .px(px(24.0))
        .py(px(14.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(left)
        .child(right_actions)
}
