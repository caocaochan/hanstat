package io.github.caocaochan.hanstat

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Base64
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import java.io.File
import java.net.Inet4Address
import java.security.KeyStore
import java.security.SecureRandom
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executor
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject

internal data class PairedDesktop(
    val desktopId: String,
    val desktopName: String,
    val certPin: String,
    val secret: String,
    val lastHost: String,
    val lastPort: Int = LanDefaultPersistentPort,
    val lastSyncMs: Long = 0L,
    val autoSync: Boolean = true,
    val prefs: LanPeerSyncPrefs = LanPeerSyncPrefs(),
)

internal data class DiscoveredDesktop(
    val desktopId: String,
    val serviceName: String,
    val host: String,
    val port: Int,
)

internal class LanPeerStore(context: Context) {
    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences("lan_sync_identity", Context.MODE_PRIVATE)
    private val file = AtomicFile(File(appContext.filesDir, "lan/peers.json"))
    private val lock = Any()

    fun deviceId(): String = synchronized(lock) {
        prefs.getString("device_id", null)?.takeIf { it.length >= 16 }?.let { return it }
        val bytes = ByteArray(16)
        SecureRandom().nextBytes(bytes)
        val created = bytes.toHexString()
        prefs.edit { putString("device_id", created) }
        created
    }

    fun deviceName(): String =
        Build.MODEL?.trim()?.takeIf { it.isNotEmpty() }?.take(64) ?: "Android"

    fun list(): List<PairedDesktop> = synchronized(lock) { loadLocked() }

    fun upsert(desktop: PairedDesktop): List<PairedDesktop> = synchronized(lock) {
        val current = loadLocked().filterNot { it.desktopId == desktop.desktopId }
        val next = listOf(desktop) + current
        saveLocked(next)
        next
    }

    fun update(desktopId: String, transform: (PairedDesktop) -> PairedDesktop): List<PairedDesktop> =
        synchronized(lock) {
            val current = loadLocked()
            val next = current.map { if (it.desktopId == desktopId) transform(it) else it }
            saveLocked(next)
            next
        }

    fun remove(desktopId: String): List<PairedDesktop> = synchronized(lock) {
        val next = loadLocked().filterNot { it.desktopId == desktopId }
        saveLocked(next)
        next
    }

    private fun loadLocked(): List<PairedDesktop> {
        if (!file.baseFile.isFile) return emptyList()
        return runCatching {
            val raw = String(file.readFully(), Charsets.UTF_8)
            val root = JSONObject(raw)
            val arr = root.optJSONArray("peers") ?: return emptyList()
            buildList {
                for (i in 0 until arr.length()) {
                    val obj = arr.optJSONObject(i) ?: continue
                    val id = obj.optString("desktop_id").trim()
                    val pin = obj.optString("cert_pin").trim().lowercase()
                    val secret = decodeSecret(obj.optString("secret", "")) ?: continue
                    if (id.isEmpty() || pin.length != 64 || secret.length != 64) continue
                    add(
                        PairedDesktop(
                            desktopId = id,
                            desktopName = obj.optString("desktop_name").trim().ifEmpty { "Desktop" },
                            certPin = pin,
                            secret = secret,
                            lastHost = obj.optString("last_host").trim(),
                            lastPort = obj.optInt("last_port", LanDefaultPersistentPort).coerceIn(1, 65535),
                            lastSyncMs = obj.optLong("last_sync_ms", 0L).coerceAtLeast(0L),
                            autoSync = obj.optBoolean("auto_sync", true),
                            prefs = LanPeerSyncPrefs.fromJson(obj.optJSONObject("prefs")),
                        ),
                    )
                }
            }
        }.getOrDefault(emptyList())
    }

    private fun saveLocked(peers: List<PairedDesktop>) {
        val arr = JSONArray()
        for (peer in peers) {
            arr.put(
                JSONObject()
                    .put("desktop_id", peer.desktopId)
                    .put("desktop_name", peer.desktopName)
                    .put("cert_pin", peer.certPin)
                    .put("secret", encodeSecret(peer.secret))
                    .put("last_host", peer.lastHost)
                    .put("last_port", peer.lastPort)
                    .put("last_sync_ms", peer.lastSyncMs)
                    .put("auto_sync", peer.autoSync)
                    .put("prefs", peer.prefs.json()),
            )
        }
        val payload = JSONObject()
            .put("version", 1)
            .put("peers", arr)
            .toString()
            .toByteArray(Charsets.UTF_8)
        file.baseFile.parentFile?.mkdirs()
        val out = file.startWrite()
        try {
            out.write(payload)
            file.finishWrite(out)
        } catch (e: Exception) {
            file.failWrite(out)
            throw e
        }
    }

    private fun keystoreKey(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getEntry(KeyAlias, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(
                KeyAlias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun encodeSecret(secret: String): String = runCatching {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, keystoreKey())
        val iv = cipher.iv
        val blob = byteArrayOf(iv.size.toByte()) + iv + cipher.doFinal(secret.toByteArray(Charsets.UTF_8))
        "enc:" + Base64.encodeToString(blob, Base64.NO_WRAP)
    }.getOrElse {
        "plain:$secret"
    }

    private fun decodeSecret(stored: String): String? = when {
        stored.startsWith("enc:") -> runCatching {
            val blob = Base64.decode(stored.removePrefix("enc:"), Base64.NO_WRAP)
            val ivLen = blob[0].toInt() and 0xFF
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, keystoreKey(), GCMParameterSpec(128, blob, 1, ivLen))
            String(cipher.doFinal(blob, 1 + ivLen, blob.size - 1 - ivLen), Charsets.UTF_8)
        }.getOrNull()
        stored.startsWith("plain:") -> stored.removePrefix("plain:")
        else -> null
    }

    private companion object {
        const val KeyAlias = "yedu-lan-peer-secret"
    }
}

internal fun isPrivateIpv4(address: String): Boolean {
    val parts = address.split('.')
    if (parts.size != 4) return false
    val nums = parts.map { it.toIntOrNull() ?: return false }
    if (nums.any { it !in 0..255 }) return false
    return nums[0] == 10 ||
        (nums[0] == 172 && nums[1] in 16..31) ||
        (nums[0] == 192 && nums[1] == 168) ||
        (nums[0] == 169 && nums[1] == 254)
}

/**
 * Foreground-only mDNS/DNS-SD browser for `_yedu._tcp.` desktop listeners.
 * Acquires the Wi-Fi multicast lock only while started and releases everything on [stop].
 */
internal class NsdDiscovery(
    context: Context,
    private val onUpdate: (Map<String, DiscoveredDesktop>) -> Unit,
) {
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(Context.NSD_SERVICE) as? NsdManager
    private val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private val mainExecutor: Executor = ContextCompat.getMainExecutor(appContext)
    private val lock = Any()
    private val foundByService = ConcurrentHashMap<String, DiscoveredDesktop>()
    private val api34Callbacks = ConcurrentHashMap<String, Any>()
    private var multicastLock: WifiManager.MulticastLock? = null
    private var listener: NsdManager.DiscoveryListener? = null
    private var running = false

    fun start() {
        synchronized(lock) {
            if (running) return
            val manager = nsd ?: return
            running = true
            multicastLock = runCatching {
                wifi?.createMulticastLock("yedu-lan-mdns")?.apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }.getOrNull()
            val dl = object : NsdManager.DiscoveryListener {
                override fun onDiscoveryStarted(regType: String) = Unit
                override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                    if (!serviceInfo.serviceType.contains("_yedu._tcp")) return
                    resolve(serviceInfo)
                }

                override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                    unregisterCallback(serviceInfo.serviceName)
                    if (foundByService.remove(serviceInfo.serviceName) != null) {
                        publish()
                    }
                }

                override fun onDiscoveryStopped(serviceType: String) = Unit
                override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                    stop()
                }

                override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                    stop()
                }
            }
            listener = dl
            runCatching {
                manager.discoverServices(LanMdnsServiceType, NsdManager.PROTOCOL_DNS_SD, dl)
            }.onFailure {
                stop()
            }
        }
    }

    fun stop() {
        val toUnregister: List<Any>
        val dl: NsdManager.DiscoveryListener?
        val mLock: WifiManager.MulticastLock?
        synchronized(lock) {
            if (!running && listener == null) return
            running = false
            dl = listener
            listener = null
            mLock = multicastLock
            multicastLock = null
            toUnregister = api34Callbacks.values.toList()
            api34Callbacks.clear()
        }
        val manager = nsd
        if (manager != null && dl != null) {
            runCatching { manager.stopServiceDiscovery(dl) }
        }
        if (Build.VERSION.SDK_INT >= 34 && manager != null) {
            for (cb in toUnregister) {
                runCatching {
                    @Suppress("NewApi")
                    manager.unregisterServiceInfoCallback(cb as NsdManager.ServiceInfoCallback)
                }
            }
        }
        runCatching {
            if (mLock?.isHeld == true) mLock.release()
        }
    }

    private fun resolve(serviceInfo: NsdServiceInfo) {
        val manager = nsd ?: return
        if (Build.VERSION.SDK_INT >= 34) {
            val name = serviceInfo.serviceName
            unregisterCallback(name)
            @Suppress("NewApi")
            val cb = object : NsdManager.ServiceInfoCallback {
                override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
                    api34Callbacks.remove(name)
                }

                override fun onServiceUpdated(info: NsdServiceInfo) {
                    recordResolved(info)
                }

                override fun onServiceLost() {
                    if (foundByService.remove(name) != null) publish()
                }

                override fun onServiceInfoCallbackUnregistered() {
                    api34Callbacks.remove(name)
                }
            }
            api34Callbacks[name] = cb
            runCatching {
                @Suppress("NewApi")
                manager.registerServiceInfoCallback(serviceInfo, mainExecutor, cb)
            }.onFailure {
                api34Callbacks.remove(name)
            }
        } else {
            @Suppress("DEPRECATION")
            runCatching {
                manager.resolveService(
                    serviceInfo,
                    object : NsdManager.ResolveListener {
                        override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) = Unit
                        override fun onServiceResolved(info: NsdServiceInfo) {
                            recordResolved(info)
                        }
                    },
                )
            }
        }
    }

    private fun unregisterCallback(serviceName: String) {
        val existing = api34Callbacks.remove(serviceName) ?: return
        val manager = nsd ?: return
        if (Build.VERSION.SDK_INT >= 34) {
            runCatching {
                @Suppress("NewApi")
                manager.unregisterServiceInfoCallback(existing as NsdManager.ServiceInfoCallback)
            }
        }
    }

    private fun recordResolved(info: NsdServiceInfo) {
        val idBytes = info.attributes["id"] ?: return
        val desktopId = String(idBytes, Charsets.UTF_8).trim()
        if (desktopId.isEmpty()) return
        val hostAddress = pickIpv4(info) ?: return
        val port = info.port.takeIf { it in 1..65535 } ?: return
        foundByService[info.serviceName] = DiscoveredDesktop(
            desktopId = desktopId,
            serviceName = info.serviceName,
            host = hostAddress,
            port = port,
        )
        publish()
    }

    private fun pickIpv4(info: NsdServiceInfo): String? {
        if (Build.VERSION.SDK_INT >= 34) {
            @Suppress("NewApi")
            for (addr in info.hostAddresses) {
                if (addr is Inet4Address) {
                    val ip = addr.hostAddress ?: continue
                    if (isPrivateIpv4(ip)) return ip
                }
            }
        }
        @Suppress("DEPRECATION")
        val legacy = info.host as? Inet4Address
        val ip = legacy?.hostAddress
        return ip?.takeIf(::isPrivateIpv4)
    }

    private fun publish() {
        val byId = LinkedHashMap<String, DiscoveredDesktop>()
        for (entry in foundByService.values) {
            byId[entry.desktopId] = entry
        }
        mainExecutor.execute { onUpdate(byId) }
    }
}
