package io.github.caocaochan.hanstat

import android.content.Context
import android.os.Build
import android.view.View

/**
 * Standard-flavor Boox bridge: zero Onyx SDK dependency.
 * Keeps reflection-only best-effort EPD hooks if a Boox device happens to run the standard build.
 */
internal object BooxPlatform {
    val sdkBundled: Boolean = false

    val isBooxDevice: Boolean by lazy {
        val signature = listOf(Build.MANUFACTURER, Build.BRAND, Build.PRODUCT, Build.DEVICE)
            .joinToString(" ")
            .lowercase()
        signature.contains("onyx") || signature.contains("boox")
    }

    val deviceLabel: String by lazy {
        listOf(Build.MANUFACTURER, Build.MODEL)
            .map { it.trim() }
            .filter { it.isNotEmpty() }
            .distinct()
            .joinToString(" ")
            .ifBlank { "Android device" }
    }

    private val epdClass: Class<*>? by lazy {
        if (!isBooxDevice) return@lazy null
        listOf(
            "com.onyx.android.sdk.api.device.epd.EpdController",
            "com.onyx.android.sdk.device.EpdController",
            "android.onyx.EpdController",
        ).firstNotNullOfOrNull { name -> runCatching { Class.forName(name) }.getOrNull() }
    }

    fun probe(context: Context): BooxCapabilities = BooxCapabilities(
        isBooxDevice = isBooxDevice,
        sdkBundled = false,
        deviceLabel = deviceLabel,
        supportsRefreshMode = epdClass != null,
    )

    fun applyRefreshMode(view: View?, mode: BooxRefreshMode, secondaryView: View? = null): Boolean {
        val cls = epdClass ?: return false
        val views = buildList {
            if (view != null) add(view)
            if (secondaryView != null && secondaryView !== view) add(secondaryView)
        }
        if (views.isEmpty()) return false
        if (mode == BooxRefreshMode.SystemDefault) {
            clearRefreshMode(view, secondaryView)
            return true
        }
        return runCatching {
            val updateModeClass = Class.forName("com.onyx.android.sdk.api.device.epd.UpdateMode")
            val wanted = when (mode) {
                BooxRefreshMode.SystemDefault -> return@runCatching false
                BooxRefreshMode.Normal -> listOf("GU")
                BooxRefreshMode.Regal -> listOf("REGAL", "REGAL_D", "GU")
                BooxRefreshMode.Balanced -> listOf("DU_QUALITY", "GU_FAST", "DU")
                BooxRefreshMode.A2 -> listOf("DU", "ANIMATION")
                BooxRefreshMode.XMode -> listOf("ANIMATION_X", "DU")
            }
            val constant = wanted.firstNotNullOfOrNull { n ->
                updateModeClass.enumConstants?.firstOrNull { (it as Enum<*>).name == n }
            } ?: return@runCatching false
            val method = cls.getMethod("setViewDefaultUpdateMode", View::class.java, updateModeClass)
            for (target in views) {
                method.invoke(null, target, constant)
            }
            true
        }.getOrDefault(false)
    }

    fun clearRefreshMode(view: View?, secondaryView: View? = null) {
        val cls = epdClass ?: return
        if (view != null) {
            quietly { cls.getMethod("resetViewUpdateMode", View::class.java).invoke(null, view) }
        }
        if (secondaryView != null && secondaryView !== view) {
            quietly { cls.getMethod("resetViewUpdateMode", View::class.java).invoke(null, secondaryView) }
        }
    }

    fun requestFullRefresh(view: View?, deep: Boolean): Boolean {
        val cls = epdClass ?: return false
        val target = view ?: return false
        return runCatching {
            val updateModeClass = Class.forName("com.onyx.android.sdk.api.device.epd.UpdateMode")
            val targetName = if (deep) "DEEP_GC" else "GC"
            val gcMode = updateModeClass.enumConstants?.firstOrNull { (it as Enum<*>).name == targetName }
                ?: updateModeClass.enumConstants?.firstOrNull { (it as Enum<*>).name == "GC" }
                ?: return@runCatching false
            val invalidateMethod = runCatching {
                cls.getMethod("invalidate", View::class.java, updateModeClass)
            }.getOrNull()
            if (invalidateMethod != null) {
                invalidateMethod.invoke(null, target, gcMode)
                return@runCatching true
            }
            val repaintMethod = runCatching {
                cls.getMethod("repaintEveryThing", updateModeClass)
            }.getOrNull()
            if (repaintMethod != null) {
                repaintMethod.invoke(null, gcMode)
                return@runCatching true
            }
            false
        }.getOrDefault(false)
    }

    fun applyDither(enabled: Boolean) {
        val cls = epdClass ?: return
        quietly { cls.getMethod("enableDither", Boolean::class.javaPrimitiveType).invoke(null, enabled) }
    }

    fun requestRegalRepaint(view: View?, mode: BooxRefreshMode = BooxRefreshMode.Regal): Boolean = false

    fun readContrast(): BooxContrastState? = null
    fun setContrast(level: Int): Boolean = false
    fun setHighContrast(enabled: Boolean): Boolean = false
    fun readFrontLight(context: Context, caps: BooxCapabilities): BooxFrontLightState? = null
    fun setColdLightIndex(context: Context, caps: BooxCapabilities, index: Int): Boolean = false
    fun setWarmLightIndex(context: Context, caps: BooxCapabilities, index: Int): Boolean = false
    fun setSingleBrightness(context: Context, caps: BooxCapabilities, value: Int): Boolean = false
    fun readEacState(context: Context): BooxEacState? = null
    fun setAppEacEnabled(context: Context, enabled: Boolean): Boolean = false
    fun setEacRefreshConfigEnabled(context: Context, enabled: Boolean): Boolean = false
}
