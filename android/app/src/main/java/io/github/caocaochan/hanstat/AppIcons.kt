package io.github.caocaochan.hanstat

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/**
 * The launcher icon designs from `assets/icons` (the same choice as the desktop's
 * Appearance > App icon). Each is an activity-alias of [MainActivity] in the
 * manifest, with that design's adaptive icon; exactly one alias is enabled, and
 * that one is the launcher entry. The enabled state is the setting itself; only
 * a choice not yet applied is kept, in the `app_icon` preferences.
 */
internal enum class AppIcon(val alias: String, val label: String, val mipmap: Int) {
    Default("AppIconDefault", "Default", R.mipmap.yedu_default),
    Moonrise("AppIconMoonrise", "Moonrise", R.mipmap.yedu_moonrise),
    Echo("AppIconEcho", "Echo", R.mipmap.yedu_echo),
    Rooftop("AppIconRooftop", "Rooftop", R.mipmap.yedu_rooftop),
    BlossomLake("AppIconBlossomLake", "Blossom Lake", R.mipmap.yedu_blossom_lake),
    ;

    /** Aliases are named in the manifest's namespace, which stays the same across flavors. */
    fun component(context: Context) =
        ComponentName(context.packageName, "${MainActivity::class.java.`package`!!.name}.$alias")

    companion object {
        private const val PREFS = "app_icon"
        private const val PENDING = "pending"

        private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

        /** The design whose alias is enabled (the manifest enables only [Default]). */
        private fun enabled(context: Context): AppIcon {
            val pm = context.packageManager
            return entries.firstOrNull { icon ->
                when (pm.getComponentEnabledSetting(icon.component(context))) {
                    PackageManager.COMPONENT_ENABLED_STATE_ENABLED -> true
                    PackageManager.COMPONENT_ENABLED_STATE_DEFAULT -> icon == Default
                    else -> false
                }
            } ?: Default
        }

        /** The chosen design: one waiting for [applyPending], else the enabled one. */
        fun current(context: Context): AppIcon =
            prefs(context).getString(PENDING, null)?.let { name -> entries.firstOrNull { it.name == name } }
                ?: enabled(context)

        /**
         * Choose [icon]. It is switched when the app leaves the screen
         * ([applyPending]): disabling the alias that started this task makes
         * Android close the task, which would throw the user out mid-use.
         */
        fun choose(context: Context, icon: AppIcon) {
            if (icon == enabled(context)) {
                prefs(context).edit().remove(PENDING).apply()
            } else {
                prefs(context).edit().putString(PENDING, icon.name).apply()
            }
        }

        /**
         * Make the chosen design the launcher entry (from MainActivity.onStop).
         * The new alias is enabled before the others are disabled, so the app
         * always has one. DONT_KILL_APP keeps the process (and read-aloud)
         * running; Android still closes the old task, so the app reopens on its
         * start screen, and launchers may drop a home-screen shortcut to the old alias.
         */
        fun applyPending(context: Context) {
            val name = prefs(context).getString(PENDING, null) ?: return
            prefs(context).edit().remove(PENDING).apply()
            val icon = entries.firstOrNull { it.name == name } ?: return
            val pm = context.packageManager
            pm.setComponentEnabledSetting(
                icon.component(context),
                PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
                PackageManager.DONT_KILL_APP,
            )
            entries.filter { it != icon }.forEach { other ->
                pm.setComponentEnabledSetting(
                    other.component(context),
                    PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                    PackageManager.DONT_KILL_APP,
                )
            }
        }
    }
}

/** An icon drawn as the launcher draws it: the adaptive layers under this device's mask. */
private fun launcherBitmap(context: Context, icon: AppIcon, px: Int): ImageBitmap? {
    val drawable = context.getDrawable(icon.mipmap) ?: return null
    val bitmap = Bitmap.createBitmap(px, px, Bitmap.Config.ARGB_8888)
    drawable.setBounds(0, 0, px, px)
    drawable.draw(Canvas(bitmap))
    return bitmap.asImageBitmap()
}

/** Settings > Appearance: the launcher icon designs, the chosen one outlined. */
@Composable
internal fun AppIconPicker() {
    val p = LocalYedu.current
    val context = LocalContext.current
    var chosen by remember(context) { mutableStateOf(AppIcon.current(context)) }
    val tile = if (BuildConfig.EREADER_BUILD) 48.dp else 56.dp
    val tilePx = with(LocalDensity.current) { tile.roundToPx() }
    val bitmaps = remember(context, tilePx) {
        AppIcon.entries.associateWith { launcherBitmap(context, it, tilePx) }
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("App icon", style = MaterialTheme.typography.titleSmall)
        Text(
            "The icon in your launcher. It changes when you leave the app. Some launchers remove a home-screen shortcut when it changes; add it again from the app list.",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            AppIcon.entries.forEach { icon ->
                val selected = icon == chosen
                val shape = RoundedCornerShape(12.dp)
                Column(
                    Modifier
                        .width(tile + 24.dp)
                        .clip(shape)
                        .border(if (selected) 2.dp else 1.dp, if (selected) p.accent else p.border, shape)
                        .clickable(enabled = !selected) {
                            AppIcon.choose(context, icon)
                            chosen = AppIcon.current(context)
                        }
                        .padding(vertical = 8.dp, horizontal = 4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    bitmaps[icon]?.let { Image(it, contentDescription = null, modifier = Modifier.size(tile)) }
                    Text(
                        icon.label,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                        textAlign = TextAlign.Center,
                        maxLines = 1,
                    )
                }
            }
        }
    }
}
