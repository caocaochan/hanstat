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
    /** What this pair syncs. The computer has the same choices; the later change counts. */
    val prefs: LanPeerSyncPrefs = LanPeerSyncPrefs(),
    /** When they were last changed on either device, Unix ms. 0: they were never shared. */
    val prefsAt: Long = 0L,
    /** The messages and app version of the computer, as last seen. */
    val wire: Int = 0,
    val app: String = "",
    /** What was on at only one end when the choices became shared, to offer turning it on. */
    val differed: LanPeerSyncPrefs? = null,
) {
    fun withPrefs(next: LanPeerSyncPrefs): PairedDesktop =
        copy(prefs = next, prefsAt = maxOf(System.currentTimeMillis(), prefsAt + 1), differed = null)
}

internal data class DiscoveredDesktop(
    val desktopId: String,
    val serviceName: String,
    val host: String,
    val port: Int,
)

internal data class PairingDesktop(
    val desktopId: String,
    val desktopName: String,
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
            val version = root.optInt("version", 1)
            val arr = root.optJSONArray("peers") ?: return emptyList()
            val needsMigration = version < LanPeersConfigVersion
            val loaded = buildList {
                for (i in 0 until arr.length()) {
                    val obj = arr.optJSONObject(i) ?: continue
                    val id = obj.optString("desktop_id").trim()
                    val pin = obj.optString("cert_pin").trim().lowercase()
                    val secret = decodeSecret(obj.optString("secret", "")) ?: continue
                    if (id.isEmpty() || pin.length != 64 || secret.length != 64) continue
                    var prefs = LanPeerSyncPrefs.fromJson(obj.optJSONObject("prefs"))
                    if (needsMigration) {
                        prefs = prefs.migrateToV3(version)
                    }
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
                            prefs = prefs,
                            prefsAt = obj.optLong("prefs_at", 0L).coerceAtLeast(0L),
                            wire = obj.optInt("wire", 0),
                            app = obj.optString("app"),
                            differed = obj.optJSONObject("differed")?.let(LanPeerSyncPrefs::fromJson),
                        ),
                    )
                }
            }
            if (needsMigration) {
                runCatching { saveLocked(loaded) }
            }
            loaded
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
                    .put("prefs", peer.prefs.json())
                    .put("prefs_at", peer.prefsAt)
                    .put("wire", peer.wire)
                    .put("app", peer.app)
                    .apply { peer.differed?.let { put("differed", it.json()) } },
            )
        }
        val payload = JSONObject()
            .put("version", LanPeersConfigVersion)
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
        stored.startsWith("enc:") -> fromKeystore {
            val blob = Base64.decode(stored.removePrefix("enc:"), Base64.NO_WRAP)
            val ivLen = blob[0].toInt() and 0xFF
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, keystoreKey(), GCMParameterSpec(128, blob, 1, ivLen))
            String(cipher.doFinal(blob, 1 + ivLen, blob.size - 1 - ivLen), Charsets.UTF_8)
        }
        stored.startsWith("plain:") -> stored.removePrefix("plain:")
        else -> null
    }

    private companion object {
        const val LanPeersConfigVersion = 4
        const val KeyAlias = "yedu-lan-peer-secret"
    }
}

/** The keystore is another process, which may fail for a moment. Without its answer a sign-in or pairing would be lost. */
internal fun <T> fromKeystore(read: () -> T): T? {
    repeat(3) {
        if (it > 0) Thread.sleep(150L)
        runCatching(read).onSuccess { value -> return value }
    }
    return null
}

internal fun isPrivateIpv4(address: String): Boolean =
    io.github.caocaochan.hanstat.readerbridge.syncIsPrivateIpv4(address)

/**
 * Foreground-only mDNS/DNS-SD browser for `_yedu._tcp.` persistent desktop listeners
 * and `_yedu-pair._tcp.` active pairing windows.
 * Acquires the Wi-Fi multicast lock only while started and releases everything on [stop].
 */
internal class NsdDiscovery(
    context: Context,
    private val onUpdate: (Map<String, DiscoveredDesktop>) -> Unit,
    private val onPairingUpdate: (List<PairingDesktop>) -> Unit = {},
) {
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(Context.NSD_SERVICE) as? NsdManager
    private val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private val mainExecutor: Executor = ContextCompat.getMainExecutor(appContext)
    private val lock = Any()
    private val foundByService = ConcurrentHashMap<String, DiscoveredDesktop>()
    private val foundPairingByService = ConcurrentHashMap<String, PairingDesktop>()
    private val api34Callbacks = ConcurrentHashMap<String, Any>()
    private var multicastLock: WifiManager.MulticastLock? = null
    private var listener: NsdManager.DiscoveryListener? = null
    private var pairListener: NsdManager.DiscoveryListener? = null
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
                    resolve(serviceInfo, isPairing = false)
                }

                override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                    unregisterCallback("sync:${serviceInfo.serviceName}")
                    if (foundByService.remove(serviceInfo.serviceName) != null) {
                        publish()
                    }
                }

                override fun onDiscoveryStopped(serviceType: String) = Unit
                override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
                override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
            }
            val pl = object : NsdManager.DiscoveryListener {
                override fun onDiscoveryStarted(regType: String) = Unit
                override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                    if (!serviceInfo.serviceType.contains("_yedu-pair._tcp")) return
                    resolve(serviceInfo, isPairing = true)
                }

                override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                    unregisterCallback("pair:${serviceInfo.serviceName}")
                    if (foundPairingByService.remove(serviceInfo.serviceName) != null) {
                        publishPairing()
                    }
                }

                override fun onDiscoveryStopped(serviceType: String) = Unit
                override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
                override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
            }
            listener = dl
            pairListener = pl
            val syncOk = runCatching {
                manager.discoverServices(LanMdnsServiceType, NsdManager.PROTOCOL_DNS_SD, dl)
            }.isSuccess
            val pairOk = runCatching {
                manager.discoverServices(LanMdnsPairServiceType, NsdManager.PROTOCOL_DNS_SD, pl)
            }.isSuccess
            if (!syncOk) listener = null
            if (!pairOk) pairListener = null
            if (!syncOk && !pairOk) {
                stop()
            }
        }
    }

    fun stop() {
        val toUnregister: List<Any>
        val dl: NsdManager.DiscoveryListener?
        val pl: NsdManager.DiscoveryListener?
        val mLock: WifiManager.MulticastLock?
        synchronized(lock) {
            if (!running && listener == null && pairListener == null) return
            running = false
            dl = listener
            listener = null
            pl = pairListener
            pairListener = null
            mLock = multicastLock
            multicastLock = null
            toUnregister = api34Callbacks.values.toList()
            api34Callbacks.clear()
        }
        val manager = nsd
        if (manager != null && dl != null) {
            runCatching { manager.stopServiceDiscovery(dl) }
        }
        if (manager != null && pl != null) {
            runCatching { manager.stopServiceDiscovery(pl) }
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

    private fun resolve(serviceInfo: NsdServiceInfo, isPairing: Boolean) {
        val manager = nsd ?: return
        val key = "${if (isPairing) "pair" else "sync"}:${serviceInfo.serviceName}"
        if (Build.VERSION.SDK_INT >= 34) {
            unregisterCallback(key)
            @Suppress("NewApi")
            val cb = object : NsdManager.ServiceInfoCallback {
                override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
                    api34Callbacks.remove(key)
                }

                override fun onServiceUpdated(info: NsdServiceInfo) {
                    if (isPairing) recordPairingResolved(info) else recordResolved(info)
                }

                override fun onServiceLost() {
                    if (isPairing) {
                        if (foundPairingByService.remove(serviceInfo.serviceName) != null) publishPairing()
                    } else {
                        if (foundByService.remove(serviceInfo.serviceName) != null) publish()
                    }
                }

                override fun onServiceInfoCallbackUnregistered() {
                    api34Callbacks.remove(key)
                }
            }
            api34Callbacks[key] = cb
            runCatching {
                @Suppress("NewApi")
                manager.registerServiceInfoCallback(serviceInfo, mainExecutor, cb)
            }.onFailure {
                api34Callbacks.remove(key)
            }
        } else {
            @Suppress("DEPRECATION")
            runCatching {
                manager.resolveService(
                    serviceInfo,
                    object : NsdManager.ResolveListener {
                        override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) = Unit
                        override fun onServiceResolved(info: NsdServiceInfo) {
                            if (isPairing) recordPairingResolved(info) else recordResolved(info)
                        }
                    },
                )
            }
        }
    }

    private fun unregisterCallback(key: String) {
        val existing = api34Callbacks.remove(key) ?: return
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

    private fun recordPairingResolved(info: NsdServiceInfo) {
        val idBytes = info.attributes["id"] ?: return
        val desktopId = String(idBytes, Charsets.UTF_8).trim()
        if (desktopId.isEmpty()) return
        val name = info.attributes["name"]?.let { String(it, Charsets.UTF_8).trim() }
            ?.takeIf { it.isNotEmpty() } ?: "Desktop"
        val hostAddress = pickIpv4(info) ?: return
        val port = info.port.takeIf { it in 1..65535 } ?: return
        foundPairingByService[info.serviceName] = PairingDesktop(
            desktopId = desktopId,
            desktopName = name.take(64),
            serviceName = info.serviceName,
            host = hostAddress,
            port = port,
        )
        publishPairing()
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

    private fun publishPairing() {
        val byId = LinkedHashMap<String, PairingDesktop>()
        for (entry in foundPairingByService.values) {
            byId[entry.desktopId] = entry
        }
        val list = byId.values.toList()
        mainExecutor.execute { onPairingUpdate(list) }
    }
}
