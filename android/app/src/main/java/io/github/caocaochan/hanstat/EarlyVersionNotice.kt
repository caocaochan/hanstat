package io.github.caocaochan.hanstat

import android.content.SharedPreferences
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.edit

private const val EARLY_VERSION_SEEN = "early_version_notice_seen"
private const val FIRST_RUN_WIZARD_DONE = "first_run_wizard_done"

internal fun earlyVersionNoticeSeen(preferences: SharedPreferences): Boolean =
    preferences.getBoolean(EARLY_VERSION_SEEN, false)

internal fun markEarlyVersionNoticeSeen(preferences: SharedPreferences) =
    preferences.edit { putBoolean(EARLY_VERSION_SEEN, true) }

/**
 * True once the user has completed or skipped the first-run setup wizard, or if this
 * installation already existed before the wizard was introduced (`early_version_notice_seen`).
 */
internal fun firstRunWizardCompleted(preferences: SharedPreferences): Boolean =
    preferences.getBoolean(FIRST_RUN_WIZARD_DONE, false) || earlyVersionNoticeSeen(preferences)

internal fun markFirstRunWizardCompleted(preferences: SharedPreferences) =
    preferences.edit {
        putBoolean(FIRST_RUN_WIZARD_DONE, true)
        putBoolean(EARLY_VERSION_SEEN, true)
    }

/** Shown once, before anything else, on the first start after install. */
@Composable
internal fun EarlyVersionScreen(onContinue: () -> Unit) {
    val p = LocalYedu.current
    Box(Modifier.fillMaxSize().background(p.base).safeDrawingPadding(), contentAlignment = Alignment.Center) {
        Column(
            Modifier.widthIn(max = 520.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(28.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            BrandedTitle()
            Spacer(Modifier.height(8.dp))
            Text(
                "This is an early version",
                style = MaterialTheme.typography.headlineSmall,
                color = p.text,
                modifier = Modifier.semantics { heading() },
            )
            Text(
                "夜读 for Android is still in early development. Things might break, change from one update to the next, " +
                    "or not be implemented yet.",
                style = MaterialTheme.typography.bodyLarge,
                color = p.text,
            )
            Text(
                "New versions come out often. 夜读 checks for one each time it starts, or look in Settings → About & updates.",
                style = MaterialTheme.typography.bodyMedium,
                color = p.muted,
            )
            Spacer(Modifier.height(8.dp))
            Button(
                onClick = onContinue,
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(containerColor = p.accent, contentColor = p.onAccent),
            ) { Text("Got it") }
        }
    }
}
