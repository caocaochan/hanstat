package io.github.caocaochan.hanstat

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SetupWizardLogicTest {
    @Test
    fun firstRunHasAllTenSteps() {
        val steps = SetupWizardLogic.stepsFor(SetupWizardMode.FirstRun, isEreader = false)
        assertEquals(10, steps.size)
        assertEquals(SetupWizardStep.Welcome, steps.first())
        assertEquals(SetupWizardStep.Finish, steps.last())
    }

    @Test
    fun addLanguagesPrunesGlobalStepsAndEuropeanModels() {
        val jaSteps = SetupWizardLogic.stepsFor(
            SetupWizardMode.AddLanguages(listOf(BookLanguage.Japanese)),
            isEreader = false,
        )
        assertEquals(
            listOf(
                SetupWizardStep.Models,
                SetupWizardStep.Dictionaries,
                SetupWizardStep.Fonts,
                SetupWizardStep.Vocabulary,
                SetupWizardStep.AnkiAndSync,
                SetupWizardStep.Finish,
            ),
            jaSteps,
        )

        val deSteps = SetupWizardLogic.stepsFor(
            SetupWizardMode.AddLanguages(listOf(BookLanguage.German)),
            isEreader = false,
        )
        assertFalse(SetupWizardStep.Models in deSteps)
        assertFalse(SetupWizardStep.Comics in deSteps)
        assertEquals(SetupWizardStep.Dictionaries, deSteps.first())

        val ereaderJa = SetupWizardLogic.stepsFor(
            SetupWizardMode.AddLanguages(listOf(BookLanguage.Japanese)),
            isEreader = true,
        )
        assertFalse(SetupWizardStep.Models in ereaderJa)
    }

    @Test
    fun recommendationsMatchChosenLanguagesAndSkipInstalled() {
        val langs = setOf("zh", "ja", "de", "fr")
        val models = SetupWizardLogic.recommendedModelIds(langs, setOf(AnalysisModelId.Ltp))
        assertEquals(setOf(AnalysisModelId.Sudachi), models)

        val dicts = SetupWizardLogic.recommendedDictIds(langs, setOf("cc-cedict"))
        assertEquals(setOf("jitendex", "wty-de-en", "wty-fr-en"), dicts)

        // German + French deduplicate to one Latin signature font.
        val fonts = SetupWizardLogic.recommendedFontIds(langs, emptySet())
        assertEquals(
            setOf("lxgw-wenkai-screen-1.530", "shippori-mincho-1.02", "font-literata"),
            fonts,
        )
        assertTrue(SetupWizardLogic.fontMatchesLanguages("en", setOf("de")))
        assertFalse(SetupWizardLogic.fontMatchesLanguages("ja", setOf("de")))
    }

    @Test
    fun visibleLanguageHelpersScopeToStudiedAndExistingOnly() {
        // Empty studied + empty existing falls back to all supported language groups.
        assertEquals(
            BookLanguage.languageGroups.map { it.dictCode },
            visibleLanguageCodes(emptyList(), emptyList()),
        )

        // Studied languages keep user order and union with concrete existing languages only.
        assertEquals(
            listOf("ja", "de", "ko"),
            visibleLanguageCodes(listOf("ja", "de"), listOf("ko", "ja")),
        )
        assertEquals(
            BookLanguage.Japanese,
            defaultVisibleLanguage(listOf("ja", "de")),
        )
        assertEquals(
            listOf(BookLanguage.Japanese, BookLanguage.German),
            visibleBookLanguages(listOf("ja", "de"), emptyList(), BookLanguage.entries),
        )
        // Chinese expands to both Simplified & Traditional when filtering BookLanguage.entries.
        assertEquals(
            listOf(BookLanguage.Simplified, BookLanguage.Traditional),
            visibleBookLanguages(listOf("zh"), emptyList(), BookLanguage.entries),
        )

        val jaOnly = visibleLanguageFlags(listOf("ja"))
        assertTrue(jaOnly.hasJa)
        assertTrue(jaOnly.hasCjk)
        assertTrue(jaOnly.hasZhOrJa)
        assertFalse(jaOnly.hasZh)
        assertFalse(jaOnly.hasKo)
        assertFalse(jaOnly.hasLatin)
        assertFalse(jaOnly.hasGenderLang)
        assertFalse(jaOnly.hasCatalogues)

        val deOnly = visibleLanguageFlags(listOf("de"))
        assertTrue(deOnly.hasLatin)
        assertTrue(deOnly.hasGenderLang)
        assertFalse(deOnly.hasCjk)
        assertFalse(deOnly.hasEs)
        assertFalse(deOnly.hasCatalogues)
    }
}
