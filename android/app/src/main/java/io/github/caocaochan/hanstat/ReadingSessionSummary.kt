package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord
import java.text.NumberFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.roundToInt

internal data class SessionSummaryUiModel(
    val sessionIds: List<String> = emptyList(),
    val bookId: String,
    val bookTitle: String,
    val language: BookLanguage,
    val isPastSession: Boolean,
    val canResumeReader: Boolean,
    val startSecs: Long,
    val endSecs: Long,
    val segmentCount: Int,
    val readSeconds: Int,
    val readChars: Int,
    val listenSeconds: Int,
    val listenChars: Int,
    val audioSeconds: Double,
    val audioChars: Int,
    val goalListening: Boolean,
    val speedAudio: Boolean,
    val avgSpeedCpm: Int?,
    val fallbackSpeedCpm: Int,
    val bookTotalChars: Int,
    val bookProgressStart: Float?,
    val bookProgressEnd: Float,
    val dayTotalSeconds: Int,
    val dayTotalChars: Int,
    val dayGoalMinutes: Int,
    val dayGoalChars: Int,
    val streakCurrent: Int,
    val streakLongest: Int,
    val sessionMergeGapMinutes: Int = 15,
) {
    val effectiveSeconds: Int
        get() = if (goalListening) readSeconds + listenSeconds else readSeconds

    val effectiveChars: Int
        get() = if (goalListening) readChars + listenChars else readChars

    val sessionSpeedCpm: Int?
        get() = if (speedAudio) {
            computeSpeedCpm(readChars + audioChars, readSeconds.toDouble() + audioSeconds)
        } else {
            computeSpeedCpm(readChars, readSeconds.toDouble())
        }

    val hasGoal: Boolean
        get() = dayGoalMinutes > 0 || dayGoalChars > 0

    val goalProgress: Float
        get() = if (hasGoal) {
            dailyGoalProgress(dayTotalSeconds, dayTotalChars, dayGoalMinutes, dayGoalChars)
        } else {
            0f
        }

    val goalMet: Boolean
        get() = hasGoal &&
            (dayGoalMinutes <= 0 || dayTotalSeconds >= dayGoalMinutes * 60) &&
            (dayGoalChars <= 0 || dayTotalChars >= dayGoalChars)
}

internal data class RemoveSessionConfirmModel(
    val sessionIds: List<String>,
    val bookTitle: String,
    val language: BookLanguage,
    val dateLabel: String,
    val durationSeconds: Int,
    val chars: Long,
    val segmentCount: Int = sessionIds.size.coerceAtLeast(1),
    val sessionMergeGapMinutes: Int = 15,
)

internal fun removeSessionConfirmFromMerged(
    bookTitle: String,
    language: BookLanguage,
    merged: MergedBookSessionRecord,
    goalListening: Boolean,
    sessionMergeGapMinutes: Int = 15,
): RemoveSessionConfirmModel {
    val effSecs = (merged.readSecs.coerceAtLeast(0.0) +
        if (goalListening) merged.listenSecs.coerceAtLeast(0.0) else 0.0).roundToInt()
    val effChars = merged.readChars.toLong() +
        if (goalListening) merged.listenChars.toLong() else 0L
    return RemoveSessionConfirmModel(
        sessionIds = merged.sessionIds,
        bookTitle = bookTitle,
        language = language,
        dateLabel = formatSessionDateRange(merged.startSecs.toLong(), merged.endSecs.toLong()),
        durationSeconds = effSecs,
        chars = effChars,
        segmentCount = merged.segmentCount.toInt().coerceAtLeast(merged.sessionIds.size).coerceAtLeast(1),
        sessionMergeGapMinutes = sessionMergeGapMinutes.coerceIn(0, 120),
    )
}

private fun sessionUnitLabels(lang: BookLanguage): Triple<String, String, String> = when {
    lang == BookLanguage.Korean -> Triple("Syllables read", "spm", "syl")
    lang.isLatin -> Triple("Words read", "wpm", "words")
    else -> Triple("Characters read", "cpm", "ch")
}

private fun sessionUnitPlural(lang: BookLanguage): String = when {
    lang == BookLanguage.Korean -> "syllables"
    lang.isLatin -> "words"
    else -> "characters"
}

private fun sessionUnitHeader(lang: BookLanguage): String = when {
    lang == BookLanguage.Korean -> "SYLLABLES"
    lang.isLatin -> "WORDS"
    else -> "CHARACTERS"
}

internal fun formatSessionDateRange(startSecs: Long, endSecs: Long, zone: ZoneId = ZoneId.systemDefault()): String {
    val ts = if (startSecs > 0L) startSecs else endSecs
    if (ts <= 0L) return "Recorded session"
    val today = LocalDate.now(zone)
    val startZoned = Instant.ofEpochSecond(ts).atZone(zone)
    val endTs = maxOf(endSecs, ts)
    val endZoned = Instant.ofEpochSecond(endTs).atZone(zone)
    val date = startZoned.toLocalDate()
    val dayStr = when (date) {
        today -> "Today"
        today.minusDays(1) -> "Yesterday"
        else -> {
            val pat = if (date.year == today.year) "MMM d" else "MMM d, yyyy"
            date.format(DateTimeFormatter.ofPattern(pat, Locale.getDefault()))
        }
    }
    val hm = DateTimeFormatter.ofPattern("HH:mm", Locale.getDefault())
    val sHm = startZoned.format(hm)
    val eHm = endZoned.format(hm)
    return if (endTs - ts < 60L && sHm == eHm) {
        "$dayStr · $sHm"
    } else {
        "$dayStr · $sHm – $eHm"
    }
}

internal fun formatSessionDateForConfirm(
    startSecs: Long,
    endSecs: Long,
    fallbackDayEpoch: Long?,
    zone: ZoneId = ZoneId.systemDefault(),
): String {
    if (startSecs > 0L || endSecs > 0L) {
        return formatSessionDateRange(startSecs, endSecs, zone)
    }
    if (fallbackDayEpoch != null) {
        val today = LocalDate.now(zone)
        val date = LocalDate.ofEpochDay(fallbackDayEpoch)
        return when (date) {
            today -> "Today"
            today.minusDays(1) -> "Yesterday"
            else -> {
                val pat = if (date.year == today.year) "MMM d" else "MMM d, yyyy"
                date.format(DateTimeFormatter.ofPattern(pat, Locale.getDefault()))
            }
        }
    }
    return "Recorded session"
}

private fun formatShortDayLabel(unixSecs: Long, zone: ZoneId = ZoneId.systemDefault()): String {
    if (unixSecs <= 0L) return "Earlier"
    val today = LocalDate.now(zone)
    val date = Instant.ofEpochSecond(unixSecs).atZone(zone).toLocalDate()
    return when (date) {
        today -> "Today"
        today.minusDays(1) -> "Yesterday"
        else -> {
            val pat = if (date.year == today.year) "MMM d" else "MMM d, yyyy"
            date.format(DateTimeFormatter.ofPattern(pat, Locale.getDefault()))
        }
    }
}

@Composable
private fun SummaryBadge(label: String, tint: Color, ink: Color) {
    val eink = BuildConfig.EREADER_BUILD
    Box(
        Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(if (eink) Color.Transparent else tint.copy(alpha = 0.14f))
            .border(1.dp, if (eink) ink else tint.copy(alpha = 0.34f), RoundedCornerShape(6.dp))
            .padding(horizontal = 7.dp, vertical = 2.dp),
    ) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = ink, maxLines = 1)
    }
}

@Composable
private fun GoalRing(
    progress: Float,
    arcColor: Color,
    trackColor: Color,
    textColor: Color,
    modifier: Modifier = Modifier.size(56.dp),
) {
    val clamped = progress.coerceIn(0f, 1f)
    Box(modifier, contentAlignment = Alignment.Center) {
        Canvas(Modifier.matchParentSize()) {
            val stroke = 6.dp.toPx()
            val inset = stroke / 2f
            val arcSize = Size(size.width - stroke, size.height - stroke)
            drawArc(
                color = trackColor,
                startAngle = 0f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = arcSize,
                // On e-ink a thin circle, for the arc to stand out.
                style = Stroke(width = if (BuildConfig.EREADER_BUILD) 1.dp.toPx() else stroke, cap = StrokeCap.Round),
            )
            if (clamped > 0.005f) {
                drawArc(
                    color = arcColor,
                    startAngle = -90f,
                    sweepAngle = clamped * 360f,
                    useCenter = false,
                    topLeft = Offset(inset, inset),
                    size = arcSize,
                    style = Stroke(width = stroke, cap = StrokeCap.Round),
                )
            }
        }
        Text(
            "${(clamped * 100f).roundToInt().coerceIn(0, 100)}%",
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.SemiBold,
            color = textColor,
        )
    }
}

@Composable
internal fun ReadingSessionSummaryDialog(
    model: SessionSummaryUiModel,
    book: LibraryBook?,
    onDismiss: () -> Unit,
    onResumeReading: (() -> Unit)? = null,
    onWords: (() -> Unit)? = null,
    onRemove: (() -> Unit)? = null,
    achievement: String? = null,
) {
    val p = LocalYedu.current
    val eink = BuildConfig.EREADER_BUILD
    val nf = remember { NumberFormat.getIntegerInstance() }
    val (unitLbl, paceUnit, unitShort) = sessionUnitLabels(model.language)
    val speed = model.sessionSpeedCpm
    val dateRange = remember(model.startSecs, model.endSecs) {
        formatSessionDateRange(model.startSecs, model.endSecs)
    }

    val durationSub = when {
        model.listenSeconds >= 60 && model.readSeconds >= 60 ->
            "${formatReadingDuration(model.readSeconds)} read · ${formatReadingDuration(model.listenSeconds)} listen"
        model.listenSeconds >= 60 && model.readSeconds < 60 -> "Read aloud"
        else -> "Active reading"
    }

    val paceDelta: Triple<String, Color, Color>? = when {
        speed != null && model.avgSpeedCpm != null && model.avgSpeedCpm >= 10 -> {
            val diff = speed - model.avgSpeedCpm
            when {
                diff >= 3 -> Triple("+$diff vs 30d avg", p.green, p.green)
                diff <= -3 -> Triple("$diff vs 30d avg", p.muted, p.border)
                else -> Triple("On 30d avg", p.tealText, p.teal)
            }
        }
        speed != null -> Triple("Session pace", p.muted, p.border)
        else -> null
    }

    val endPct = (model.bookProgressEnd * 100f).coerceIn(0f, 100f)
    val gainedPct: Float? = when {
        model.bookProgressStart != null && model.bookProgressEnd > model.bookProgressStart + 0.0005f ->
            (model.bookProgressEnd - model.bookProgressStart) * 100f
        model.bookTotalChars > 0 && model.effectiveChars > 0 ->
            ((model.effectiveChars.toDouble() / model.bookTotalChars.toDouble()) * 100.0).coerceAtMost(100.0).toFloat()
        else -> null
    }
    val progressHeadline = if (model.bookProgressStart != null && model.bookProgressEnd > model.bookProgressStart + 0.004f) {
        "${(model.bookProgressStart * 100f).roundToInt().coerceIn(0, 100)}% → ${endPct.roundToInt()}%"
    } else {
        "${endPct.roundToInt()}% complete"
    }
    val estRemSecs = if (model.bookTotalChars > 0 && endPct < 99.5f) {
        val cpm = (speed ?: model.avgSpeedCpm ?: model.fallbackSpeedCpm).coerceAtLeast(30)
        val remChars = model.bookTotalChars * (1.0 - model.bookProgressEnd.coerceIn(0f, 1f))
        ((remChars / cpm.toDouble()) * 60.0).roundToInt().coerceAtLeast(0)
    } else null

    val shape = RoundedCornerShape(18.dp)
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        NoDim()
        Column(
            Modifier
                .padding(horizontal = 16.dp, vertical = 20.dp)
                .widthIn(max = 460.dp)
                .fillMaxWidth()
                .clip(shape)
                .background(p.base)
                .border(1.dp, p.border, shape),
        ) {
            // 1. Editorial header with book cover, title, and time range
            val headerMod = if (eink) {
                Modifier.fillMaxWidth().background(p.base)
            } else {
                Modifier.fillMaxWidth().background(
                    Brush.linearGradient(
                        listOf(p.accent.copy(alpha = 0.14f), p.teal.copy(alpha = 0.05f)),
                    ),
                )
            }
            Row(
                headerMod.padding(horizontal = 18.dp, vertical = 16.dp),
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                verticalAlignment = Alignment.Top,
            ) {
                if (book != null) {
                    Cover(book, Modifier.width(50.dp))
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SummaryBadge(
                            if (model.isPastSession) "PAST SESSION" else "READING SESSION",
                            p.accent,
                            p.accentText,
                        )
                        if (model.segmentCount > 1) {
                            SummaryBadge("${model.segmentCount} merged", p.teal, p.tealText)
                        }
                    }
                    Text(
                        model.bookTitle,
                        style = MaterialTheme.typography.titleMedium,
                        fontFamily = if (model.language.isChinese) LocalChineseUiFont.current ?: FontFamily.Serif else FontFamily.Serif,
                        color = p.text,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Symbol(Glyph.Calendar, p.muted, size = 14)
                        Text(dateRange, style = MaterialTheme.typography.bodySmall, color = p.muted)
                    }
                }
                GlyphButton(Glyph.Close, "Close", onClick = onDismiss)
            }
            HorizontalDivider(color = p.border.soft(0.6f))

            // 2. Scrollable stats body
            PagedColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f, fill = false),
                inner = Modifier
                    .padding(horizontal = 18.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                // Hero 3-metric row
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    SummaryMetricTile(
                        kicker = "TIME READ",
                        value = formatReadingDuration(model.effectiveSeconds),
                        valueColor = p.accentText,
                        subtitle = durationSub,
                        modifier = Modifier.weight(1f),
                    )
                    SummaryMetricTile(
                        kicker = sessionUnitHeader(model.language),
                        value = if (model.effectiveChars > 0) nf.format(model.effectiveChars) else "—",
                        valueColor = p.text,
                        subtitle = unitLbl,
                        modifier = Modifier.weight(1f),
                    )
                    SummaryMetricTile(
                        kicker = "PACE",
                        value = speed?.let { "${nf.format(it)} $paceUnit" } ?: "—",
                        valueColor = p.tealText,
                        subtitle = paceDelta?.first ?: "Read more",
                        subtitleColor = paceDelta?.second ?: p.muted,
                        modifier = Modifier.weight(1f),
                    )
                }

                // Book progress card
                if (model.bookTotalChars > 0 || model.bookProgressEnd > 0f) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .pageGroup()
                            .clip(RoundedCornerShape(12.dp))
                            .background(p.mantle)
                            .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
                            .padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Symbol(Glyph.Reader, p.tealText, size = 14)
                                Text("BOOK PROGRESS", style = MaterialTheme.typography.labelSmall, color = p.muted)
                            }
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                if (gainedPct != null && gainedPct >= 0.05f) {
                                    val gainStr = if (gainedPct >= 1f) "+%.1f%%".format(gainedPct) else "+%.2f%%".format(gainedPct)
                                    SummaryBadge(gainStr, p.teal, p.tealText)
                                }
                                Text(progressHeadline, style = MaterialTheme.typography.labelMedium, color = p.text)
                            }
                        }
                        ProgressLine(model.bookProgressEnd, p.teal, Modifier.fillMaxWidth())
                        val remLine = when {
                            endPct >= 99.5f -> "Book finished!"
                            estRemSecs != null && estRemSecs > 0 -> buildString {
                                append("~${formatReadingDuration(estRemSecs)} remaining")
                                if (speed != null) append(" at ${nf.format(speed)} $paceUnit")
                            }
                            else -> "${endPct.roundToInt()}% through the book"
                        }
                        Text(remLine, style = MaterialTheme.typography.bodySmall, color = p.muted)
                    }
                }

                // Daily goal & streak context card
                Row(
                    Modifier
                        .fillMaxWidth()
                        .pageGroup()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.mantle)
                        .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
                        .padding(14.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (model.hasGoal) {
                        GoalRing(
                            progress = model.goalProgress,
                            arcColor = if (model.goalMet) p.green else p.accent,
                            trackColor = p.border.soft(0.45f),
                            textColor = if (model.goalMet) p.green else p.text,
                        )
                    }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            val title = when {
                                model.goalMet && model.isPastSession -> "Daily goal reached"
                                model.goalMet -> "Daily goal met!"
                                model.isPastSession -> "${formatShortDayLabel(maxOf(model.endSecs, model.startSecs))} total"
                                else -> "Today's reading"
                            }
                            Text(title, style = MaterialTheme.typography.titleSmall, color = p.text)
                            if (model.goalMet) {
                                Symbol(Glyph.Complete, p.green, size = 15, filled = true)
                            }
                        }
                        val detail = if (model.hasGoal) {
                            buildList {
                                if (model.dayGoalMinutes > 0) {
                                    add("${formatReadingDuration(model.dayTotalSeconds)} / ${model.dayGoalMinutes} min")
                                }
                                if (model.dayGoalChars > 0) {
                                    add("${nf.format(model.dayTotalChars)} / ${nf.format(model.dayGoalChars)} $unitShort")
                                }
                            }.joinToString(" · ")
                        } else {
                            buildList {
                                add(formatReadingDuration(model.dayTotalSeconds))
                                if (model.dayTotalChars > 0) add("${nf.format(model.dayTotalChars)} $unitShort")
                            }.joinToString(" · ")
                        }
                        Text(detail, style = MaterialTheme.typography.bodySmall, color = p.muted)
                    }
                    if (!model.isPastSession && model.streakCurrent > 0) {
                        val isRecord = model.streakCurrent >= model.streakLongest && model.streakCurrent > 1
                        Column(
                            Modifier
                                .clip(RoundedCornerShape(10.dp))
                                .background(if (eink) Color.Transparent else p.peach.copy(alpha = 0.14f))
                                .border(1.dp, if (eink) p.text else p.peach.soft(0.35f), RoundedCornerShape(10.dp))
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                            horizontalAlignment = Alignment.End,
                        ) {
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(3.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Symbol(Glyph.Streak, if (eink) p.text else p.peach, size = 14, filled = true)
                                Text(
                                    "${model.streakCurrent}d streak",
                                    style = MaterialTheme.typography.labelMedium,
                                    color = if (eink) p.text else p.peach,
                                )
                            }
                            Text(
                                if (isRecord) "Personal best!" else "Best: ${model.streakLongest}d",
                                style = MaterialTheme.typography.labelSmall,
                                color = p.muted,
                            )
                        }
                    }
                }
            }

            if (achievement != null) Text(achievement, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
                style = MaterialTheme.typography.bodyMedium, color = p.accentText)

            // 3. Footer actions
            HorizontalDivider(color = p.border.soft(0.6f))
            val canRemove = model.isPastSession && onRemove != null && model.sessionIds.isNotEmpty()
            Row(
                Modifier
                    .fillMaxWidth()
                    .background(p.mantle)
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (canRemove) {
                    TextButton(
                        onClick = onRemove,
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp),
                    ) {
                        Text("Remove", color = p.red)
                    }
                    Box(Modifier.weight(1f))
                } else {
                    Text(
                        if (model.isPastSession) {
                            if (model.sessionMergeGapMinutes > 0) {
                                "Merged < ${model.sessionMergeGapMinutes} min apart"
                            } else {
                                "Past reading session"
                            }
                        } else {
                            "Toggle in Settings"
                        },
                        style = MaterialTheme.typography.labelSmall,
                        color = p.muted,
                        modifier = Modifier.weight(1f),
                    )
                }
                onWords?.let {
                    TextButton(
                        onClick = it,
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp),
                    ) {
                        Text(if (canRemove) "Words" else "Words learned")
                    }
                }
                if (model.canResumeReader && onResumeReading != null) {
                    OutlinedButton(
                        onClick = onResumeReading,
                        shape = RoundedCornerShape(10.dp),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                    ) {
                        Text("Resume")
                    }
                }
                Button(
                    onClick = onDismiss,
                    shape = RoundedCornerShape(10.dp),
                    contentPadding = PaddingValues(horizontal = 18.dp, vertical = 6.dp),
                ) {
                    Text("Done")
                }
            }
        }
    }
}

@Composable
private fun SummaryMetricTile(
    kicker: String,
    value: String,
    valueColor: Color,
    subtitle: String,
    modifier: Modifier = Modifier,
    subtitleColor: Color = LocalYedu.current.muted,
) {
    val p = LocalYedu.current
    Column(
        modifier
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
            .padding(horizontal = 10.dp, vertical = 11.dp),
        verticalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        Text(kicker, style = MaterialTheme.typography.labelSmall, color = p.muted, maxLines = 1)
        FitText(
            value,
            style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
            color = valueColor,
        )
        Text(
            subtitle,
            style = MaterialTheme.typography.labelSmall,
            color = subtitleColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BookReadingSessionsCard(
    sessions: List<MergedBookSessionRecord>,
    language: BookLanguage,
    bookTotalChars: Int,
    trackerSettings: ReadingTrackerSettings,
    onSelectSession: (MergedBookSessionRecord) -> Unit,
    onRemoveSession: ((MergedBookSessionRecord) -> Unit)? = null,
) {
    if (sessions.isEmpty()) return
    val p = LocalYedu.current
    var allOpen by rememberSaveable { mutableStateOf(false) }
    val totalSecs = remember(sessions, trackerSettings.goalListening) {
        sessions.sumOf { s ->
            val r = s.readSecs.coerceAtLeast(0.0)
            val l = if (trackerSettings.goalListening) s.listenSecs.coerceAtLeast(0.0) else 0.0
            (r + l).roundToInt()
        }
    }

    val (_, paceUnit, _) = sessionUnitLabels(language)
    val nf = remember { NumberFormat.getIntegerInstance() }
    val avgPace = remember(sessions, trackerSettings.speedAudio) {
        val totalReadSecs = sessions.sumOf { it.readSecs.coerceAtLeast(0.0) }
        val totalReadChars = sessions.sumOf { it.readChars.toLong() }.toInt()
        if (trackerSettings.speedAudio) {
            val totalAudioSecs = sessions.sumOf { it.audioSecs.coerceAtLeast(0.0) }
            val totalAudioChars = sessions.sumOf { it.audioChars.toLong() }.toInt()
            computeSpeedCpm(totalReadChars + totalAudioChars, totalReadSecs + totalAudioSecs)
        } else {
            computeSpeedCpm(totalReadChars, totalReadSecs)
        }
    }
    val summaryHeaderText = buildList {
        add("${sessions.size} ${if (sessions.size == 1) "session" else "sessions"}")
        add("${formatReadingDuration(totalSecs)} total")
        if (avgPace != null) add("avg ${nf.format(avgPace)} $paceUnit")
    }.joinToString(" · ")

    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("Reading sessions", style = MaterialTheme.typography.titleSmall, color = p.text)
                Text(
                    summaryHeaderText,
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
            }
            if (sessions.size > 5) {
                TextButton(
                    onClick = { allOpen = true },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                ) {
                    Text("View all (${sessions.size})")
                }
            }
        }

        sessions.take(5).forEachIndexed { idx, sess ->
            if (idx > 0) {
                HorizontalDivider(color = p.border.soft(0.35f))
            }
            BookSessionListRow(
                session = sess,
                language = language,
                bookTotalChars = bookTotalChars,
                trackerSettings = trackerSettings,
                onClick = { onSelectSession(sess) },
                onRemove = onRemoveSession?.takeIf { sess.sessionIds.isNotEmpty() }?.let { fn -> { fn(sess) } },
            )
        }
    }

    if (allOpen) {
        YeduSheet(
            close = { allOpen = false },
            color = p.base,
        ) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 18.dp)
                    .padding(bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column {
                        Text("Reading sessions", style = MaterialTheme.typography.titleMedium, color = p.text)
                        val gapMins = trackerSettings.sessionMergeGapMinutes.coerceIn(0, 120)
                        val countLabel = "${sessions.size} ${if (sessions.size == 1) "session" else "sessions"}"
                        val sheetSummary = if (gapMins > 0) {
                            "$countLabel (merged < $gapMins min apart) · ${formatReadingDuration(totalSecs)} total"
                        } else {
                            "$countLabel · ${formatReadingDuration(totalSecs)} total"
                        }
                        Text(
                            sheetSummary,
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                    }
                    GlyphButton(Glyph.Close, "Close") { allOpen = false }
                }
                HorizontalDivider(color = p.border.soft(0.5f))
                PagedLazyColumn(
                    modifier = Modifier.fillMaxWidth().heightIn(max = 460.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    itemsIndexed(sessions) { idx, sess ->
                        if (idx > 0) HorizontalDivider(color = p.border.soft(0.3f))
                        BookSessionListRow(
                            session = sess,
                            language = language,
                            bookTotalChars = bookTotalChars,
                            trackerSettings = trackerSettings,
                            onClick = {
                                allOpen = false
                                onSelectSession(sess)
                            },
                            onRemove = onRemoveSession?.takeIf { sess.sessionIds.isNotEmpty() }?.let { fn ->
                                {
                                    allOpen = false
                                    fn(sess)
                                }
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun BookSessionListRow(
    session: MergedBookSessionRecord,
    language: BookLanguage,
    bookTotalChars: Int,
    trackerSettings: ReadingTrackerSettings,
    onClick: () -> Unit,
    onRemove: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val nf = remember { NumberFormat.getIntegerInstance() }
    val (_, paceUnit, unitShort) = sessionUnitLabels(language)
    val effSecs = (session.readSecs.coerceAtLeast(0.0) +
        if (trackerSettings.goalListening) session.listenSecs.coerceAtLeast(0.0) else 0.0).roundToInt()
    val effChars = session.readChars.toLong() +
        if (trackerSettings.goalListening) session.listenChars.toLong() else 0L
    val speed = if (trackerSettings.speedAudio) {
        computeSpeedCpm(
            (session.readChars + session.audioChars).toInt(),
            session.readSecs + session.audioSecs,
        )
    } else {
        computeSpeedCpm(session.readChars.toInt(), session.readSecs)
    }
    val sp = session.startProgress
    val ep = session.endProgress
    val pctGain = when {
        sp != null && ep != null && ep > sp + 0.0005f -> (ep - sp) * 100f
        bookTotalChars > 0 && effChars > 0L ->
            ((effChars.toDouble() / bookTotalChars.toDouble()) * 100.0).coerceAtMost(100.0).toFloat()
        else -> null
    }
    val dateLabel = formatSessionDateRange(session.startSecs.toLong(), session.endSecs.toLong())
    val metaLine = buildList {
        if (effChars > 0L) add("${nf.format(effChars)} $unitShort")
        if (speed != null) add("${nf.format(speed)} $paceUnit")
        if (pctGain != null && pctGain >= 0.1f) add("+%.1f%%".format(pctGain))
        if (session.segmentCount > 1u) add("${session.segmentCount} merged")
    }.joinToString(" · ")

    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 8.dp, horizontal = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Symbol(Glyph.Duration, p.accentText, size = 16)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                dateLabel,
                style = MaterialTheme.typography.bodyMedium,
                color = p.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (metaLine.isNotEmpty()) {
                Text(
                    metaLine,
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Text(
            formatReadingDuration(effSecs),
            style = MaterialTheme.typography.labelLarge,
            color = p.accentText,
        )
        if (onRemove != null) {
            GlyphButton(Glyph.Delete, "Remove session", onClick = onRemove)
        }
        Symbol(Glyph.Next, p.muted, size = 16)
    }
}

@Composable
internal fun RemoveSessionConfirmDialog(
    model: RemoveSessionConfirmModel,
    syncActive: Boolean,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    val p = LocalYedu.current
    val eink = BuildConfig.EREADER_BUILD
    val nf = remember { NumberFormat.getIntegerInstance() }
    val count = model.segmentCount.coerceAtLeast(model.sessionIds.size).coerceAtLeast(1)
    val (unitLbl, _, _) = sessionUnitLabels(model.language)
    val unitPlural = sessionUnitPlural(model.language)
    val charsText = "${nf.format(model.chars.coerceAtLeast(0L))} $unitPlural"
    val durText = formatReadingDuration(model.durationSeconds.coerceAtLeast(0))

    @Composable
    fun FactRow(label: String, value: String, isBookTitle: Boolean = false) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(label, style = MaterialTheme.typography.bodySmall, color = p.muted)
            Text(
                value,
                style = MaterialTheme.typography.bodyMedium,
                fontFamily = if (isBookTitle && model.language.isChinese) {
                    LocalChineseUiFont.current ?: FontFamily.Serif
                } else {
                    null
                },
                color = p.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 12.dp),
            )
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(
                if (count > 1) "Remove $count reading sessions?" else "Remove reading session?",
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (eink) p.base else p.mantle)
                        .border(1.dp, p.border.soft(0.7f), RoundedCornerShape(10.dp))
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    FactRow("Book", model.bookTitle, isBookTitle = true)
                    FactRow("Date", model.dateLabel)
                    FactRow("Duration", durText)
                    FactRow(unitLbl, charsText)
                }
                if (count > 1) {
                    val gapMins = model.sessionMergeGapMinutes.coerceIn(0, 120)
                    val mergeNote = if (gapMins > 0) {
                        val unit = if (gapMins == 1) "minute" else "minutes"
                        "This row combines $count sessions less than $gapMins $unit apart. All $count sessions will be removed. To remove a single session, open it in Progress."
                    } else {
                        "This row combines $count sessions. All $count sessions will be removed. To remove a single session, open it in Progress."
                    }
                    Text(
                        mergeNote,
                        style = MaterialTheme.typography.bodySmall,
                        color = p.text,
                    )
                }
                Text(
                    if (count > 1) {
                        "This can’t be undone. Only these reading sessions are removed — the book, reading position, read mark, notes, saved words, known words and flashcards are kept."
                    } else {
                        "This can’t be undone. Only this reading session is removed — the book, reading position, read mark, notes, saved words, known words and flashcards are kept."
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                if (syncActive) {
                    Text(
                        if (count > 1) {
                            "These sessions will also be removed on synced devices."
                        } else {
                            "This session will also be removed on synced devices."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(
                    if (count > 1) "Remove $count sessions" else "Remove",
                    color = p.red,
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel")
            }
        },
    )
}
