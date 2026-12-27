package io.github.caocaochan.hanstat

import android.content.Context
import android.os.Build
import android.view.View
import com.onyx.android.sdk.api.device.FrontLightController
import com.onyx.android.sdk.api.device.GlobalContrastController
import com.onyx.android.sdk.api.device.eac.SimpleEACManage
import com.onyx.android.sdk.api.device.epd.EpdController
import com.onyx.android.sdk.api.device.epd.UpdateMode
import com.onyx.android.sdk.api.device.epd.UpdateOption

/**
 * Onyx / Boox hardware controller backed by the pinned `onyxsdk-device` AAR (ereader flavor only).
 * Every hardware call is guarded by [isBooxDevice] and `runCatching` so non-Boox Android e-readers
 * (Bigme, Meebook, Kobo, etc.) and differing Boox firmware versions degrade safely with zero crashes.
 */
internal object BooxPlatform {
    val sdkBundled: Boolean = true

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
            .ifBlank { "Onyx Boox" }
    }

    fun probe(context: Context): BooxCapabilities {
        if (!isBooxDevice) {
            return BooxCapabilities(
                isBooxDevice = false,
                sdkBundled = true,
                deviceLabel = deviceLabel,
            )
        }
        val supportsRegal = runCatching { EpdController.supportRegal() }.getOrDefault(false)
        val supportsRefreshMode = runCatching {
            EpdController.getAppScopeRefreshMode()
            true
        }.getOrDefault(false) || supportsRegal

        val maxContrast = runCatching { GlobalContrastController.getMaxContrastLevel() }.getOrDefault(0)
        val curContrast = runCatching { GlobalContrastController.getGlobalContrast() }.getOrDefault(-1)
        val supportsContrast = maxContrast > 0 && curContrast >= 0

        val hasCtm = runCatching { FrontLightController.hasCTMBrightness(context) }.getOrDefault(false)
        val coldValues = if (hasCtm) {
            runCatching { FrontLightController.getColdLightValues(context)?.toList().orEmpty() }.getOrDefault(emptyList())
        } else {
            emptyList()
        }
        val warmValues = if (hasCtm) {
            runCatching { FrontLightController.getWarmLightValues(context)?.toList().orEmpty() }.getOrDefault(emptyList())
        } else {
            emptyList()
        }
        val supportsCtm = hasCtm && (coldValues.isNotEmpty() || warmValues.isNotEmpty())

        val hasFl = !supportsCtm && runCatching { FrontLightController.hasFLBrightness(context) }.getOrDefault(false)
        val flMin = if (hasFl) runCatching { FrontLightController.getBrightnessMinimum(context) }.getOrDefault(0) else 0
        val flMax = if (hasFl) runCatching { FrontLightController.getBrightnessMaximum(context) }.getOrDefault(0) else 0
        val supportsFl = hasFl && flMax > flMin

        val supportsEac = runCatching {
            SimpleEACManage.getInstance().isSupportEAC(context.packageName)
        }.getOrDefault(false)

        val supportsNight = runCatching { EpdController.isSupportNightMode() }.getOrDefault(false)

        return BooxCapabilities(
            isBooxDevice = true,
            sdkBundled = true,
            deviceLabel = deviceLabel,
            supportsRegal = supportsRegal,
            supportsRefreshMode = supportsRefreshMode,
            supportsGlobalContrast = supportsContrast,
            maxContrastLevel = maxContrast.coerceAtLeast(0),
            supportsCtmFrontLight = supportsCtm,
            supportsSingleFrontLight = supportsFl,
            supportsEacControl = supportsEac,
            supportsNightMode = supportsNight,
            coldValues = coldValues,
            warmValues = warmValues,
            brightnessMin = flMin,
            brightnessMax = flMax,
        )
    }

    fun applyRefreshMode(view: View?, mode: BooxRefreshMode): Boolean {
        if (!isBooxDevice) return false
        return runCatching {
            when (mode) {
                BooxRefreshMode.SystemDefault -> {
                    runCatching { EpdController.clearAppScopeUpdate() }
                    if (view != null) runCatching { EpdController.resetViewUpdateMode(view) }
                    true
                }
                BooxRefreshMode.Normal -> {
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.NORMAL) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.GU) }.getOrDefault(false)
                    appOk || viewOk
                }
                BooxRefreshMode.Regal -> {
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.REGAL) }.getOrDefault(false)
                    val targetMode = if (runCatching { EpdController.supportRegal() }.getOrDefault(true)) {
                        UpdateMode.REGAL
                    } else {
                        UpdateMode.GU
                    }
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, targetMode) }.getOrDefault(false)
                    appOk || viewOk
                }
                BooxRefreshMode.Balanced -> {
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.FAST_QUALITY) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.DU_QUALITY) }.getOrDefault(false)
                    appOk || viewOk
                }
                BooxRefreshMode.A2 -> {
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.FAST) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.DU) }.getOrDefault(false)
                    appOk || viewOk
                }
                BooxRefreshMode.XMode -> {
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.FAST_X) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.ANIMATION_X) }.getOrDefault(false)
                    appOk || viewOk
                }
            }
        }.getOrDefault(false)
    }

    fun clearRefreshMode(view: View?) {
        if (!isBooxDevice) return
        runCatching { EpdController.clearAppScopeUpdate() }
        if (view != null) {
            runCatching { EpdController.resetViewUpdateMode(view) }
        }
    }

    fun requestFullRefresh(view: View?, deep: Boolean): Boolean {
        if (!isBooxDevice) return false
        val mode = if (deep) UpdateMode.DEEP_GC else UpdateMode.GC
        return runCatching {
            if (view != null) {
                EpdController.invalidate(view, mode)
                runCatching { EpdController.applyGCOnce() }
                true
            } else {
                EpdController.repaintEveryThing(mode)
                true
            }
        }.getOrElse {
            runCatching {
                EpdController.applyGCOnce()
                true
            }.getOrDefault(false)
        }
    }

    fun applyDither(enabled: Boolean) {
        if (!isBooxDevice) return
        runCatching { EpdController.enableDither(enabled) }
    }

    fun requestRegalRepaint(view: View?): Boolean {
        if (!isBooxDevice || view == null) return false
        return runCatching {
            val mode = if (runCatching { EpdController.supportRegal() }.getOrDefault(true)) {
                UpdateMode.REGAL
            } else {
                UpdateMode.GU
            }
            EpdController.invalidate(view, mode)
            true
        }.getOrDefault(false)
    }

    fun readContrast(): BooxContrastState? {
        if (!isBooxDevice) return null
        return runCatching {
            val max = GlobalContrastController.getMaxContrastLevel()
            val cur = GlobalContrastController.getGlobalContrast()
            if (max <= 0 || cur < 0) return null
            val high = runCatching { GlobalContrastController.isHighContrastEnabled() }.getOrDefault(false)
            BooxContrastState(level = cur.coerceIn(0, max), maxLevel = max, highContrast = high)
        }.getOrNull()
    }

    fun setContrast(level: Int): Boolean {
        if (!isBooxDevice) return false
        return runCatching { GlobalContrastController.setGlobalContrast(level) }.getOrDefault(false)
    }

    fun setHighContrast(enabled: Boolean): Boolean {
        if (!isBooxDevice) return false
        return runCatching {
            GlobalContrastController.setHighContrastEnabled(enabled)
            true
        }.getOrDefault(false)
    }

    fun readFrontLight(context: Context, caps: BooxCapabilities): BooxFrontLightState? {
        if (!isBooxDevice) return null
        if (caps.supportsCtmFrontLight) {
            return runCatching {
                val coldVal = FrontLightController.getColdLightConfigValue(context)
                val warmVal = FrontLightController.getWarmLightConfigValue(context)
                val coldOn = runCatching { FrontLightController.isColdLightOn(context) }.getOrDefault(coldVal > 0)
                val warmOn = runCatching { FrontLightController.isWarmLightOn(context) }.getOrDefault(warmVal > 0)
                val coldIdx = nearestIndex(caps.coldValues, coldVal)
                val warmIdx = nearestIndex(caps.warmValues, warmVal)
                BooxFrontLightState(
                    isCtm = true,
                    coldIndex = coldIdx,
                    coldMaxIndex = (caps.coldValues.size - 1).coerceAtLeast(0),
                    warmIndex = warmIdx,
                    warmMaxIndex = (caps.warmValues.size - 1).coerceAtLeast(0),
                    coldOn = coldOn,
                    warmOn = warmOn,
                )
            }.getOrNull()
        }
        if (caps.supportsSingleFrontLight) {
            return runCatching {
                val brightness = FrontLightController.getBrightness(context)
                val isOn = runCatching {
                    FrontLightController.isLightOn(context, FrontLightController.LIGHT_TYPE_FL)
                }.getOrDefault(brightness > caps.brightnessMin)
                BooxFrontLightState(
                    isCtm = false,
                    singleBrightness = brightness.coerceIn(caps.brightnessMin, caps.brightnessMax),
                    singleMin = caps.brightnessMin,
                    singleMax = caps.brightnessMax,
                    singleOn = isOn,
                )
            }.getOrNull()
        }
        return null
    }

    fun setColdLightIndex(context: Context, caps: BooxCapabilities, index: Int): Boolean {
        if (!isBooxDevice || !caps.supportsCtmFrontLight || caps.coldValues.isEmpty()) return false
        val value = caps.coldValues[index.coerceIn(0, caps.coldValues.lastIndex)]
        return runCatching {
            if (value > 0) runCatching { FrontLightController.openColdLight() }
            FrontLightController.setColdLightDeviceValue(context, value)
        }.getOrDefault(false)
    }

    fun setWarmLightIndex(context: Context, caps: BooxCapabilities, index: Int): Boolean {
        if (!isBooxDevice || !caps.supportsCtmFrontLight || caps.warmValues.isEmpty()) return false
        val value = caps.warmValues[index.coerceIn(0, caps.warmValues.lastIndex)]
        return runCatching {
            if (value > 0) runCatching { FrontLightController.openWarmLight() }
            FrontLightController.setWarmLightDeviceValue(context, value)
        }.getOrDefault(false)
    }

    fun setSingleBrightness(context: Context, caps: BooxCapabilities, value: Int): Boolean {
        if (!isBooxDevice || !caps.supportsSingleFrontLight) return false
        val clamped = value.coerceIn(caps.brightnessMin, caps.brightnessMax)
        return runCatching {
            if (clamped > caps.brightnessMin) runCatching { FrontLightController.turnOn(context) }
            FrontLightController.setBrightness(context, clamped)
        }.getOrDefault(false)
    }

    fun readEacState(context: Context): BooxEacState? {
        if (!isBooxDevice) return null
        return runCatching {
            val mgr = SimpleEACManage.getInstance()
            val pkg = context.packageName
            if (!mgr.isSupportEAC(pkg)) return null
            BooxEacState(
                appOptimizationEnabled = mgr.isAppEACEnabled(pkg),
                refreshConfigEnabled = mgr.isEACRefreshConfigEnable(pkg),
            )
        }.getOrNull()
    }

    fun setAppEacEnabled(context: Context, enabled: Boolean): Boolean {
        if (!isBooxDevice) return false
        return runCatching {
            SimpleEACManage.getInstance().setAppEACEnable(context, enabled)
            true
        }.getOrDefault(false)
    }

    fun setEacRefreshConfigEnabled(context: Context, enabled: Boolean): Boolean {
        if (!isBooxDevice) return false
        return runCatching {
            SimpleEACManage.getInstance().setEACRefreshConfigEnable(context, enabled)
            true
        }.getOrDefault(false)
    }

    private fun nearestIndex(values: List<Int>, target: Int): Int {
        if (values.isEmpty()) return 0
        var bestIdx = 0
        var bestDist = Int.MAX_VALUE
        for (i in values.indices) {
            val d = kotlin.math.abs(values[i] - target)
            if (d < bestDist) {
                bestDist = d
                bestIdx = i
            }
        }
        return bestIdx
    }
}
