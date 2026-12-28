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
import com.onyx.android.sdk.device.BaseDevice
import com.onyx.android.sdk.device.Device
import org.lsposed.hiddenapibypass.HiddenApiBypass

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

    init {
        // Must run BEFORE any com.onyx.android.sdk.* class initializes Device.currentDevice / SDMDevice,
        // because onyxsdk-device's built-in Android 9/10 double-reflection bypass fails on Android 11+
        // when targetSdk >= 30, causing View.invalidate(int), ViewUpdateHelper, and DeviceController
        // methods to resolve as null and silently no-op.
        if (isBooxDevice && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            runCatching { HiddenApiBypass.addHiddenApiExemptions("L") }
        }
    }

    private val hasNativeEpdDriver: Boolean by lazy {
        if (!isBooxDevice) return@lazy false
        runCatching {
            val dev = Device.currentDevice()
            dev != null && dev.javaClass != BaseDevice::class.java
        }.getOrDefault(false)
    }

    private val viewUpdateHelperClass: Class<*>? by lazy {
        if (!isBooxDevice) return@lazy null
        runCatching { Class.forName("android.onyx.ViewUpdateHelper") }.getOrNull()
    }

    private val hasViewInvalidate: Boolean by lazy {
        if (!hasNativeEpdDriver) return@lazy false
        runCatching {
            View::class.java.getMethod("invalidate", Int::class.javaPrimitiveType)
            true
        }.getOrElse {
            runCatching {
                View::class.java.getMethod("invalidateWithUpdateMode", Int::class.javaPrimitiveType)
                true
            }.getOrDefault(false)
        }
    }

    private val hasRepaintEverything: Boolean by lazy {
        val cls = viewUpdateHelperClass ?: return@lazy false
        if (!hasNativeEpdDriver) return@lazy false
        runCatching {
            cls.getMethod("repaintEverything", Int::class.javaPrimitiveType)
            true
        }.getOrElse {
            runCatching {
                cls.getMethod("repaintEverything")
                true
            }.getOrDefault(false)
        }
    }

    private val hasApplyGcOnce: Boolean by lazy {
        val cls = viewUpdateHelperClass ?: return@lazy false
        if (!hasNativeEpdDriver) return@lazy false
        runCatching {
            cls.getMethod("applyGCOnce")
            true
        }.getOrDefault(false)
    }

    private val hasAppScopeUpdate: Boolean by lazy {
        val cls = viewUpdateHelperClass ?: return@lazy false
        if (!hasNativeEpdDriver) return@lazy false
        runCatching {
            cls.methods.any { m ->
                m.name == "applyAppScopeUpdate" || m.name == "applyApplicationFastMode"
            }
        }.getOrDefault(false)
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
        val supportsRegal = hasNativeEpdDriver && runCatching { EpdController.supportRegal() }.getOrDefault(false)
        val supportsRefreshMode = hasNativeEpdDriver && (
            hasAppScopeUpdate ||
                hasViewInvalidate ||
                supportsRegal ||
                runCatching {
                    EpdController.getAppScopeRefreshMode()
                    true
                }.getOrDefault(false)
            )

        val maxContrast = if (hasNativeEpdDriver) {
            runCatching { GlobalContrastController.getMaxContrastLevel() }.getOrDefault(0)
        } else {
            0
        }
        val curContrast = if (maxContrast > 0) {
            runCatching { GlobalContrastController.getGlobalContrast() }.getOrDefault(-1)
        } else {
            -1
        }
        val supportsContrast = maxContrast > 0 && curContrast >= 0

        val hasCtm = hasNativeEpdDriver && runCatching { FrontLightController.hasCTMBrightness(context) }.getOrDefault(false)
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

        val hasFl = hasNativeEpdDriver && !supportsCtm && runCatching { FrontLightController.hasFLBrightness(context) }.getOrDefault(false)
        val flMin = if (hasFl) runCatching { FrontLightController.getBrightnessMinimum(context) }.getOrDefault(0) else 0
        val flMax = if (hasFl) runCatching { FrontLightController.getBrightnessMaximum(context) }.getOrDefault(0) else 0
        val supportsFl = hasFl && flMax > flMin

        val supportsEac = runCatching {
            SimpleEACManage.getInstance().isSupportEAC(context.packageName)
        }.getOrDefault(false)

        val supportsNight = hasNativeEpdDriver && runCatching { EpdController.isSupportNightMode() }.getOrDefault(false)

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
        if (!hasNativeEpdDriver) return false
        val pkg = view?.context?.packageName ?: BuildConfig.APPLICATION_ID
        return runCatching {
            when (mode) {
                BooxRefreshMode.SystemDefault -> {
                    runCatching { EpdController.clearAppScopeUpdate(true) }
                    if (view != null) runCatching { EpdController.resetViewUpdateMode(view) }
                    true
                }
                BooxRefreshMode.Normal -> {
                    val scopeOk = hasAppScopeUpdate && runCatching {
                        EpdController.applyAppScopeUpdate(pkg, true, true, UpdateMode.GU, Int.MAX_VALUE)
                    }.getOrDefault(false)
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.NORMAL) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.GU) }.getOrDefault(false)
                    scopeOk || appOk || viewOk
                }
                BooxRefreshMode.Regal -> {
                    val targetMode = if (runCatching { EpdController.supportRegal() }.getOrDefault(true)) {
                        UpdateMode.REGAL
                    } else {
                        UpdateMode.GU
                    }
                    val scopeOk = hasAppScopeUpdate && runCatching {
                        EpdController.applyAppScopeUpdate(pkg, true, true, targetMode, Int.MAX_VALUE)
                    }.getOrDefault(false)
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.REGAL) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, targetMode) }.getOrDefault(false)
                    scopeOk || appOk || viewOk
                }
                BooxRefreshMode.Balanced -> {
                    val scopeOk = hasAppScopeUpdate && runCatching {
                        EpdController.applyAppScopeUpdate(pkg, true, false, UpdateMode.DU_QUALITY, Int.MAX_VALUE)
                    }.getOrDefault(false)
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.FAST_QUALITY) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.DU_QUALITY) }.getOrDefault(false)
                    scopeOk || appOk || viewOk
                }
                BooxRefreshMode.A2 -> {
                    val scopeOk = hasAppScopeUpdate && runCatching {
                        EpdController.applyAppScopeUpdate(pkg, true, false, UpdateMode.DU, Int.MAX_VALUE)
                    }.getOrDefault(false)
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.FAST) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.DU) }.getOrDefault(false)
                    scopeOk || appOk || viewOk
                }
                BooxRefreshMode.XMode -> {
                    val scopeOk = hasAppScopeUpdate && runCatching {
                        EpdController.applyAppScopeUpdate(pkg, true, false, UpdateMode.ANIMATION_X, Int.MAX_VALUE)
                    }.getOrDefault(false)
                    val appOk = runCatching { EpdController.setAppScopeRefreshMode(UpdateOption.FAST_X) }.getOrDefault(false)
                    val viewOk = view != null && runCatching { EpdController.setViewDefaultUpdateMode(view, UpdateMode.ANIMATION_X) }.getOrDefault(false)
                    scopeOk || appOk || viewOk
                }
            }
        }.getOrDefault(false)
    }

    fun clearRefreshMode(view: View?) {
        if (!hasNativeEpdDriver) return
        runCatching { EpdController.clearAppScopeUpdate(true) }
        if (view != null) {
            runCatching { EpdController.resetViewUpdateMode(view) }
        }
    }

    fun requestFullRefresh(view: View?, deep: Boolean): Boolean {
        if (!hasNativeEpdDriver) return false
        val mode = if (deep) UpdateMode.DEEP_GC else UpdateMode.GC
        return runCatching {
            when {
                view != null && hasViewInvalidate -> {
                    EpdController.invalidate(view, mode)
                    true
                }
                hasRepaintEverything -> {
                    EpdController.repaintEveryThing(mode)
                    true
                }
                hasApplyGcOnce -> {
                    EpdController.applyGCOnce()
                    true
                }
                else -> false
            }
        }.getOrDefault(false)
    }

    fun applyDither(enabled: Boolean) {
        if (!hasNativeEpdDriver) return
        runCatching { EpdController.enableDither(enabled) }
    }

    fun requestRegalRepaint(view: View?): Boolean {
        if (!hasNativeEpdDriver || view == null || !hasViewInvalidate) return false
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
        if (!hasNativeEpdDriver) return null
        return runCatching {
            val max = GlobalContrastController.getMaxContrastLevel()
            val cur = GlobalContrastController.getGlobalContrast()
            if (max <= 0 || cur < 0) return null
            val high = runCatching { GlobalContrastController.isHighContrastEnabled() }.getOrDefault(false)
            BooxContrastState(level = cur.coerceIn(0, max), maxLevel = max, highContrast = high)
        }.getOrNull()
    }

    fun setContrast(level: Int): Boolean {
        if (!hasNativeEpdDriver) return false
        return runCatching {
            if (!GlobalContrastController.setGlobalContrast(level)) return@runCatching false
            GlobalContrastController.getGlobalContrast() == level
        }.getOrDefault(false)
    }

    fun setHighContrast(enabled: Boolean): Boolean {
        if (!hasNativeEpdDriver) return false
        return runCatching {
            GlobalContrastController.setHighContrastEnabled(enabled)
            GlobalContrastController.isHighContrastEnabled() == enabled
        }.getOrDefault(false)
    }

    fun readFrontLight(context: Context, caps: BooxCapabilities): BooxFrontLightState? {
        if (!hasNativeEpdDriver) return null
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
        if (!hasNativeEpdDriver || !caps.supportsCtmFrontLight || caps.coldValues.isEmpty()) return false
        val value = caps.coldValues[index.coerceIn(0, caps.coldValues.lastIndex)]
        return runCatching {
            if (value > 0) runCatching { FrontLightController.openColdLight() }
            FrontLightController.setColdLightDeviceValue(context, value)
        }.getOrDefault(false)
    }

    fun setWarmLightIndex(context: Context, caps: BooxCapabilities, index: Int): Boolean {
        if (!hasNativeEpdDriver || !caps.supportsCtmFrontLight || caps.warmValues.isEmpty()) return false
        val value = caps.warmValues[index.coerceIn(0, caps.warmValues.lastIndex)]
        return runCatching {
            if (value > 0) runCatching { FrontLightController.openWarmLight() }
            FrontLightController.setWarmLightDeviceValue(context, value)
        }.getOrDefault(false)
    }

    fun setSingleBrightness(context: Context, caps: BooxCapabilities, value: Int): Boolean {
        if (!hasNativeEpdDriver || !caps.supportsSingleFrontLight) return false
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

    fun setAppEacEnabled(context: Context, enabled: Boolean): Boolean = false

    fun setEacRefreshConfigEnabled(context: Context, enabled: Boolean): Boolean = false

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
