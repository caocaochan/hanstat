package io.github.caocaochan.hanstat

/** Mode controlling which steps and commit behavior the Setup Wizard uses. */
internal sealed interface SetupWizardMode {
    /** Shown once on a brand-new installation (includes merged Early Version notice). */
    data object FirstRun : SetupWizardMode

    /** Re-run manually from Settings → System (pre-filled, dismissible). */
    data object Rerun : SetupWizardMode

    /** Compact mini-wizard popped up once when importing a book in new language(s). */
    data class AddLanguages(val languages: List<BookLanguage>) : SetupWizardMode
}

internal enum class SetupWizardStep(val label: String, val glyph: Glyph) {
    Welcome("Welcome", Glyph.Home),
    Languages("Languages", Glyph.Languages),
    Models("Analysis models", Glyph.Models),
    Dictionaries("Dictionaries", Glyph.Dictionary),
    Fonts("Reader fonts", Glyph.Type),
    Vocabulary("Vocabulary", Glyph.Vocabulary),
    AnkiAndSync("Cards & Sync", Glyph.Review),
    Comics("Comics", Glyph.Comics),
    Personalize("Personalize", Glyph.Theme),
    Finish("Finish", Glyph.Complete),
}

internal enum class DownloadConsent {
    Undecided,
    Yes,
    No,
}

internal enum class AnalysisModelId(
    val id: String,
    val langCode: String,
    val title: String,
    val description: String,
    val licence: String,
) {
    Ltp(
        id = "ltp-legacy",
        langCode = "zh",
        title = "LTP legacy CWS model",
        description = "Higher-accuracy Chinese word segmentation (falls back to built-in Jieba without it).",
        licence = "LTP academic/personal licence (HIT-SCIR)",
    ),
    Kiwi(
        id = "kiwi-cong-0.26.0",
        langCode = "ko",
        title = "Kiwi CoNg 0.26.0",
        description = "Korean lemma, morphology, and grammar analysis matching desktop.",
        licence = "Apache-2.0",
    ),
    Sudachi(
        id = "sudachidict-core-20261015",
        langCode = "ja",
        title = "SudachiDict core",
        description = "Japanese word segmentation, lemmas, and generated furigana.",
        licence = "Apache-2.0",
    ),
}

internal sealed interface WizardDownloadKind {
    data class Model(val model: AnalysisModelId) : WizardDownloadKind
    data class Dict(val spec: DefaultDictionarySpec) : WizardDownloadKind
    data class Font(val id: String, val family: String) : WizardDownloadKind
}

internal data class WizardDownloadItem(
    val key: String,
    val title: String,
    val subtitle: String,
    val sizeMb: Double?,
    val kind: WizardDownloadKind,
)

/** Pure, JVM-testable selection & step-routing helpers for the Android Setup Wizard. */
internal object SetupWizardLogic {
    fun availableModels(isEreader: Boolean, kiwiSupported: Boolean = true): List<AnalysisModelId> =
        AnalysisModelId.entries.filter { model ->
            when (model) {
                AnalysisModelId.Ltp -> !isEreader
                AnalysisModelId.Kiwi -> kiwiSupported
                AnalysisModelId.Sudachi -> true
            }
        }

    fun stepsFor(
        mode: SetupWizardMode,
        isEreader: Boolean,
        kiwiSupported: Boolean = true,
    ): List<SetupWizardStep> = when (mode) {
        SetupWizardMode.FirstRun, SetupWizardMode.Rerun -> listOf(
            SetupWizardStep.Welcome,
            SetupWizardStep.Languages,
            SetupWizardStep.Models,
            SetupWizardStep.Dictionaries,
            SetupWizardStep.Fonts,
            SetupWizardStep.Vocabulary,
            SetupWizardStep.AnkiAndSync,
            SetupWizardStep.Comics,
            SetupWizardStep.Personalize,
            SetupWizardStep.Finish,
        )
        is SetupWizardMode.AddLanguages -> buildList {
            val codes = mode.languages.map { it.dictCode }.toSet()
            val hasModel = availableModels(isEreader, kiwiSupported).any { it.langCode in codes }
            if (hasModel) add(SetupWizardStep.Models)
            add(SetupWizardStep.Dictionaries)
            add(SetupWizardStep.Fonts)
            add(SetupWizardStep.Vocabulary)
            add(SetupWizardStep.AnkiAndSync)
            add(SetupWizardStep.Finish)
        }
    }

    fun dictCodeForLabel(languageLabel: String): String = when (languageLabel.trim().lowercase()) {
        "chinese", "zh" -> "zh"
        "korean", "ko" -> "ko"
        "japanese", "ja" -> "ja"
        "english", "en" -> "en"
        "german", "de" -> "de"
        "french", "fr" -> "fr"
        "spanish", "es" -> "es"
        "indonesian", "id", "ind" -> "id"
        else -> "zh"
    }

    fun primaryStarterDictId(langCode: String): String? = when (langCode) {
        "zh" -> "cc-cedict"
        "ko" -> "krdict-en"
        "ja" -> "jitendex"
        "en" -> "wty-en-en"
        "de" -> "wty-de-en"
        "fr" -> "wty-fr-en"
        "es" -> "wty-es-en"
        "id" -> "wty-id-en"
        else -> null
    }

    fun signatureFontId(langCode: String): String = when (langCode) {
        "zh" -> "lxgw-wenkai-screen-1.530"
        "ja" -> "shippori-mincho-1.02"
        "ko" -> "nanum-myeongjo-2.032"
        else -> "font-literata"
    }

    fun fontMatchesLanguages(fontLangCode: String, selectedLangCodes: Set<String>): Boolean {
        val isLatinFont = fontLangCode == "latin" || fontLangCode in BookLanguage.latinCodeSet
        return if (isLatinFont) {
            selectedLangCodes.any { it in BookLanguage.latinCodeSet }
        } else {
            fontLangCode in selectedLangCodes
        }
    }

    fun fontScriptGroup(fontLangCode: String): String = when (fontLangCode) {
        "zh" -> "Chinese"
        "ja" -> "Japanese"
        "ko" -> "Korean"
        else -> "Latin (EN / DE / FR / ES / ID)"
    }

    fun recommendedModelIds(
        selectedLangCodes: Set<String>,
        installedModels: Set<AnalysisModelId>,
        availableModels: List<AnalysisModelId> = AnalysisModelId.entries,
    ): Set<AnalysisModelId> =
        availableModels
            .filter { it.langCode in selectedLangCodes && it !in installedModels }
            .toSet()

    fun recommendedDictIds(selectedLangCodes: Set<String>, installedDictIds: Set<String>): Set<String> =
        selectedLangCodes
            .mapNotNull(::primaryStarterDictId)
            .filter { it !in installedDictIds }
            .toSet()

    fun recommendedFontIds(selectedLangCodes: Set<String>, installedFontIds: Set<String>): Set<String> =
        selectedLangCodes
            .map(::signatureFontId)
            .distinct()
            .filter { it !in installedFontIds }
            .toSet()

    fun languageNativeName(lang: BookLanguage): String = when (lang) {
        BookLanguage.Simplified, BookLanguage.Traditional -> "中文"
        BookLanguage.Korean -> "한국어"
        BookLanguage.Japanese -> "日本語"
        BookLanguage.English -> "English"
        BookLanguage.German -> "Deutsch"
        BookLanguage.French -> "Français"
        BookLanguage.Spanish -> "Español"
        BookLanguage.Indonesian -> "Bahasa Indonesia"
    }

    fun languageTagline(lang: BookLanguage): String = when {
        lang == BookLanguage.Simplified || lang == BookLanguage.Traditional -> "HSK · TOCFL · LTP / Jieba"
        lang == BookLanguage.Korean -> "NIKL · Kiwi morphology"
        lang == BookLanguage.Japanese -> "JLPT · Sudachi & furigana"
        lang.isLatin -> "CEFR · Built-in analyser"
        else -> "CEFR · Built-in analyser"
    }
}
