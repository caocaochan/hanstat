package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.time.LocalDate

internal fun JSONObject.objects(key: String) = optJSONArray(key)?.let { a -> List(a.length()) { a.getJSONObject(it) } }.orEmpty()
internal fun JSONObject.date(key: String) = if (isNull(key)) "" else LocalDate.ofEpochDay(getLong(key)).toString()
private fun action(row: JSONObject, type: String) = JSONObject().put("action", type).put("id", row.getString("id"))

/** The chosen goal on Home, in the card it has in Progress. */
@Composable
internal fun GoalHome(model: OfflineLibraryModel, language: BookLanguage) = key(language.dictCode) { HomeGoal(model, language) }

@Composable
private fun HomeGoal(model: OfflineLibraryModel, language: BookLanguage) {
    val prefs = LocalContext.current.getSharedPreferences("progress", 0)
    val code = language.dictCode
    val p = LocalYedu.current
    var dismissed by remember { mutableStateOf(prefs.getBoolean("goals.dismiss.$code", false)) }
    var data by remember { mutableStateOf<JSONObject?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    fun open(patch: JSONObject) { model.vocabularyHistory = language to patch.copy() }
    LaunchedEffect(model.statsVersion, model.vocabVersion, model.books, model.history.goalVersion) {
        while (true) {
            try {
                data = model.progressGoals(code, JSONObject())
                error = null
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { error = e.told ?: "Goals unavailable" }
            delay(60000)
        }
    }
    val state = data
    val rows = state?.objects("rows").orEmpty()
    val card = rows.find { it.getString("id") == state?.optString("selected") }?.obj("card")
    val banner = rows.firstOrNull { it.getBoolean("banner") }
    if (error != null) Text(error.orEmpty(), color = p.red)
    if (state == null || card == null && banner == null && dismissed) return
    Card(true) {
        Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
            if (banner != null) {
                LaunchedEffect(banner.getJSONArray("receipts").toString()) {
                    model.history.send(JSONObject().put("op", "goal_seen").put("receipts", banner.getJSONArray("receipts")))
                }
                Say(banner.getString("celebration"), 14.5f, p.green)
                TextButton({ scope.launch {
                    try { data = model.progressGoals(code, action(banner, "ack")) }
                    catch (e: CancellationException) { throw e }
                    catch (e: Exception) { error = e.told }
                } }) { Text("Dismiss achievement") }
            }
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                Icon("target", p.accentText, 19)
                Say(card?.str("title") ?: if (rows.isEmpty()) "Set a reading or vocabulary goal" else "Ready for another goal?", 16f, p.text, Modifier.weight(1f), FontWeight.Medium)
                if (card != null) Say(card.str("percent"), 15f, p.accentText, weight = FontWeight.Medium)
            }
            if (card != null) {
                Track((card.num("n") ?: 0.0).toFloat(), p.accent, Modifier.fillMaxWidth(), 8.dp)
                Say(card.str("left").ifEmpty { card.str("value") }, 14f, p.text.copy(alpha = .85f))
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                TextButton({ open(progressStart(null, "tab" to "Goals")) }) { Text("Your goals") }
                val view = card?.obj("button")?.obj("patch")
                if (view != null) TextButton({ open(view) }) { Text("View goal") }
                if (card == null) {
                    TextButton({ open(progressStart(null, "tab" to "New goal")) }) { Text("New goal") }
                    TextButton({ dismissed = true; prefs.edit().putBoolean("goals.dismiss.$code", true).apply() }) { Text("Dismiss") }
                }
            }
        }
    }
}
