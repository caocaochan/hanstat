package io.github.caocaochan.hanstat

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Base64
import androidx.core.content.edit
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject

internal data class DropboxSyncConfig(
    val connected: Boolean = false,
    val accountLabel: String = "",
    val refreshToken: String = "",
    val lastSyncMs: Long = 0L,
    val autoSync: Boolean = true,
    val prefs: LanPeerSyncPrefs = LanPeerSyncPrefs(),
    val uploadedBookIds: Set<String> = emptySet(),
    /** So much may be uploaded in dictionaries without asking about the space. */
    val dictBytesAllowed: Long = 0L,
)

internal data class PendingDropboxOAuth(
    val codeVerifier: String,
    val state: String,
    val createdAtMs: Long,
)

internal class DropboxSyncStore(
    context: Context,
    private val stateFile: File = File(context.applicationContext.filesDir, "dropbox/state.json"),
) {
    private val appContext = context.applicationContext
    private val pendingPrefs = appContext.getSharedPreferences("dropbox_oauth_pending", Context.MODE_PRIVATE)
    private val file = AtomicFile(stateFile)
    private val lock = Any()

    fun load(): DropboxSyncConfig = synchronized(lock) {
        if (!file.baseFile.isFile) return DropboxSyncConfig()
        runCatching {
            val raw = String(file.readFully(), Charsets.UTF_8)
            val root = JSONObject(raw)
            val version = root.optInt("version", 1)
            val token = decodeToken(root.optString("refresh_token", "")).orEmpty()
            val connected = root.optBoolean("connected", false) && token.isNotEmpty()
            val uploaded = buildSet {
                val arr = root.optJSONArray("uploaded_books")
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val id = arr.optString(i).trim()
                        if (id.isNotEmpty()) add(id)
                    }
                }
            }
            var prefs = LanPeerSyncPrefs.fromJson(root.optJSONObject("prefs"))
            val needsMigration = version < DropboxConfigVersion
            if (needsMigration) {
                // Decision D2: strictly preserve all existing toggles untouched, and auto-enable
                // only brand-new v3 Default-ON categories.
                prefs = prefs.migrateToV3(version)
            }
            val loaded = DropboxSyncConfig(
                connected = connected,
                accountLabel = root.optString("account_label", "").trim(),
                refreshToken = token,
                lastSyncMs = root.optLong("last_sync_ms", 0L).coerceAtLeast(0L),
                autoSync = root.optBoolean("auto_sync", true),
                prefs = prefs,
                uploadedBookIds = uploaded,
                dictBytesAllowed = root.optLong("dict_bytes_allowed", 0L).coerceAtLeast(0L),
            )
            if (needsMigration) {
                runCatching { save(loaded) }
            }
            loaded
        }.getOrDefault(DropboxSyncConfig())
    }

    fun save(config: DropboxSyncConfig) = synchronized(lock) {
        val encodedToken = if (config.refreshToken.isNotEmpty()) encodeToken(config.refreshToken) else ""
        val payload = JSONObject()
            .put("version", DropboxConfigVersion)
            .put("connected", config.connected && config.refreshToken.isNotEmpty())
            .put("account_label", config.accountLabel)
            .put("refresh_token", encodedToken)
            .put("last_sync_ms", config.lastSyncMs)
            .put("auto_sync", config.autoSync)
            .put("prefs", config.prefs.json())
            .put("uploaded_books", JSONArray(config.uploadedBookIds.sorted()))
            .put("dict_bytes_allowed", config.dictBytesAllowed)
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

    /** Change only some of the settings. */
    fun update(change: (DropboxSyncConfig) -> DropboxSyncConfig) = synchronized(lock) { save(change(load())) }

    fun clear() = synchronized(lock) {
        clearPendingOAuth()
        save(DropboxSyncConfig())
    }

    fun savePendingOAuth(codeVerifier: String, state: String) {
        pendingPrefs.edit {
            putString("code_verifier", codeVerifier)
            putString("state", state)
            putLong("created_at_ms", System.currentTimeMillis())
        }
    }

    fun consumePendingOAuth(): PendingDropboxOAuth? {
        val verifier = pendingPrefs.getString("code_verifier", null)?.takeIf { it.isNotEmpty() }
        val state = pendingPrefs.getString("state", null)?.takeIf { it.isNotEmpty() }
        val created = pendingPrefs.getLong("created_at_ms", 0L)
        clearPendingOAuth()
        if (verifier == null || state == null) return null
        if (System.currentTimeMillis() - created > 15 * 60 * 1000L) return null
        return PendingDropboxOAuth(verifier, state, created)
    }

    fun clearPendingOAuth() {
        pendingPrefs.edit { clear() }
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

    private fun encodeToken(secret: String): String = runCatching {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, keystoreKey())
        val iv = cipher.iv
        val blob = byteArrayOf(iv.size.toByte()) + iv + cipher.doFinal(secret.toByteArray(Charsets.UTF_8))
        "enc:" + Base64.encodeToString(blob, Base64.NO_WRAP)
    }.getOrElse {
        "plain:$secret"
    }

    private fun decodeToken(stored: String): String? = when {
        stored.startsWith("enc:") -> fromKeystore {
            val blob = Base64.decode(stored.removePrefix("enc:"), Base64.NO_WRAP)
            val ivLen = blob[0].toInt() and 0xFF
            val iv = blob.copyOfRange(1, 1 + ivLen)
            val ct = blob.copyOfRange(1 + ivLen, blob.size)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, keystoreKey(), GCMParameterSpec(128, iv))
            String(cipher.doFinal(ct), Charsets.UTF_8)
        }
        stored.startsWith("plain:") -> stored.removePrefix("plain:")
        else -> null
    }

    companion object {
        const val DropboxConfigVersion = 4
        private const val KeyAlias = "yedu-dropbox-refresh-token"
    }
}
