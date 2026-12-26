package io.github.caocaochan.hanstat

import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/** Asks someone who used 夜读 before it had flashcards, once. The desktop's twin is src/desktop/views/review/offer.rs. */
@Composable
internal fun ReviewOffer(yes: () -> Unit, no: () -> Unit) {
    val p = LocalYedu.current
    YeduSheet(no, p.base, whole = true) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 20.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Text("New: flashcards", Modifier.weight(1f).semantics { heading() }, color = p.text, style = MaterialTheme.typography.headlineSmall)
                StatusBadge("Experimental")
            }
            Row(Modifier.fillMaxWidth().padding(vertical = 20.dp), Arrangement.spacedBy(20.dp), Alignment.CenterVertically) {
                MascotPicture(76.dp, modifier = Modifier.padding(start = 8.dp))
                Text(
                    "Remember the words you read, in a few minutes a day. 夜读 shows each card just before you would forget it.",
                    Modifier.weight(1f), color = p.text, style = MaterialTheme.typography.bodyLarge,
                )
            }
            for ((glyph, name, below) in listOf(
                Triple(Glyph.Import, "Bring your Anki decks", "With their dates and history. Anki itself is never changed."),
                Triple(Glyph.AddCard, "Make cards while you read", "+ in the popup keeps the word with its sentence."),
            )) {
                ThinLine()
                Row(Modifier.fillMaxWidth().padding(vertical = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    Symbol(glyph, p.accentText, 22)
                    Column(Modifier.weight(1f)) {
                        Text(name, color = p.text, style = MaterialTheme.typography.titleSmall)
                        Text(below, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            Column(Modifier.padding(top = 14.dp), Arrangement.spacedBy(10.dp)) {
                BottomButton("Turn on", act = yes)
                BottomButton("Not now", main = false, act = no)
                Text("You can change this later in Settings → Review.", Modifier.fillMaxWidth().padding(top = 4.dp), color = p.muted, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
            }
        }
    }
}

@Composable
private fun WizardChoice(
    sign: @Composable () -> Unit, name: String, below: String, on: Boolean, set: (Boolean) -> Unit, more: (@Composable ColumnScope.() -> Unit)? = null,
) {
    val p = LocalYedu.current
    YeduCard(Modifier.fillMaxWidth().then(if (on) Modifier.border(1.dp, p.accent, RoundedCornerShape(LocalYeduSurface.current.cardRadius)) else Modifier)) {
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Switch) { set(!on) }.semantics { toggleableState = ToggleableState(on) },
            Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
        ) {
            Box { sign() }
            Column(Modifier.weight(1f)) {
                Text(name, color = p.text, style = MaterialTheme.typography.titleMedium)
                Text(below, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            YeduSwitch(on, null)
        }
        if (more != null) Column(Modifier.fillMaxWidth().padding(top = 12.dp), Arrangement.spacedBy(8.dp), content = more)
    }
}

/** Flashcards in the setup wizard, here. */
@Composable
internal fun WizardReview(tab: ReviewTab) {
    val p = LocalYedu.current
    DisposableEffect(tab) {
        tab.inSetup = true
        onDispose { tab.inSetup = false }
    }
    WizardChoice(
        { Symbol(Glyph.Review, p.accentText, 26) }, "Review in 夜读", "Cards with a daily plan and a streak. No other app needed.",
        tab.enabled, tab::enable,
        if (!tab.enabled) null else ({
            tab.ruleTurn
            tab.rules?.optInt("new")?.let { new ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    NumberField("New cards a day", { tab.rules?.optInt("new") ?: new }) { tab.rule("new", it) }
                    Text("new cards a day", color = p.text, style = MaterialTheme.typography.bodyMedium)
                }
            }
            ReviewButton("Import Anki decks…", Modifier.fillMaxWidth(), Glyph.Import, onClick = tab.bringer::ask)
            tab.problem?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodySmall) }
        }),
    )
}

/** Cards in AnkiDroid, in the setup wizard. */
@Composable
internal fun WizardAnki(anki: AnkiDroidState, enable: (Boolean) -> Unit, allow: () -> Unit, refresh: () -> Unit) {
    val p = LocalYedu.current
    val here = anki.connection
    val on = anki.config.enabled && (here == AnkiConnectionState.Ready || here == AnkiConnectionState.NotAnswering)
    WizardChoice(
        { AnkiIcon(26.dp, p.accentText) }, "Connect to AnkiDroid", "Send new cards there and count words you learned.", on,
        {
            enable(it)
            if (it && here == AnkiConnectionState.PermissionNeeded) allow()
        },
        when {
            here == AnkiConnectionState.Unavailable -> ({
                Text("AnkiDroid isn't installed on this device yet.", color = p.muted, style = MaterialTheme.typography.bodySmall)
                ReviewButton("Check again", Modifier.fillMaxWidth(), onClick = refresh)
            })
            on && here == AnkiConnectionState.NotAnswering -> ({ AnkiNotAnswering(refresh) })
            on -> ({
                val cards = anki.snapshot.totalCount
                Text(
                    (if (cards > 0) "${formatCount(cards)} cards found. " else "") + "Decks and fields are in Settings → Anki.",
                    color = p.muted, style = MaterialTheme.typography.bodySmall,
                )
            })
            else -> null
        },
    )
}
