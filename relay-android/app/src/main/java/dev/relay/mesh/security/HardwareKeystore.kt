package dev.relay.mesh.security

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed Key Encryption Key (KEK) manager using Android Keystore.
 *
 * Forces StrongBox (`setIsStrongBoxBacked(true)`) on Android 9+ (API 28+)
 * when hardware-backed StrongBox is available, with automatic fallback to
 * TEE-backed AndroidKeyStore. A 32-byte master key for `relay-core` SQLite
 * secret encryption is generated randomly and stored ONLY wrapped under the
 * Keystore AES-256-GCM key in `kek.enc`.
 */
object HardwareKeystore {
    private const val TAG = "RelayKeystore"
    private const val ANDROID_KEYSTORE = "AndroidKeyStore"
    private const val KEY_ALIAS = "dev.relay.mesh.master_kek_v1"
    private const val KEK_FILE = "kek.enc"
    private const val PREFS_NAME = "relay_keystore_meta"
    private const val KEY_BACKEND = "backend"
    private const val GCM_TAG_BITS = 128
    private const val GCM_IV_LEN = 12
    private const val MASTER_KEY_BYTES = 32

    enum class SecurityBackend(val label: String) {
        STRONGBOX("StrongBox Hardware"),
        TEE("TEE Hardware Keystore"),
    }

    @Volatile
    var activeBackend: SecurityBackend = SecurityBackend.TEE
        private set

    /**
     * Loads or generates the 32-byte master key in RAM. The caller MUST wipe
     * the returned ByteArray (`fill(0)`) immediately after passing it to `RelayEngine`.
     */
    @Synchronized
    fun loadOrCreateMasterKey(context: Context): ByteArray {
        val base = File(context.filesDir, "relay").apply { mkdirs() }
        val kekFile = File(base, KEK_FILE)
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val secretKey = getOrCreateKeystoreKey(prefs)

        if (kekFile.exists()) {
            return runCatching {
                val blob = kekFile.readBytes()
                unwrapMasterKey(secretKey, blob)
            }.getOrElse { err ->
                Log.e(TAG, "Failed to unwrap KEK; recreating wrapped KEK", err)
                createAndStoreWrappedKey(kekFile, secretKey)
            }
        }
        return createAndStoreWrappedKey(kekFile, secretKey)
    }

    /**
     * Cryptographically shreds the previous wrapped KEK and generates a fresh
     * 32-byte hardware-wrapped master key. Used after panic wipe so old SQLite
     * pages cannot be decrypted while allowing immediate profile re-creation.
     */
    @Synchronized
    fun rotateMasterKey(context: Context): ByteArray {
        val base = File(context.filesDir, "relay").apply { mkdirs() }
        val kekFile = File(base, KEK_FILE)
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val secretKey = getOrCreateKeystoreKey(prefs)
        if (kekFile.exists()) {
            runCatching { kekFile.writeBytes(ByteArray(kekFile.length().toInt().coerceAtLeast(32))) }
            kekFile.delete()
        }
        return createAndStoreWrappedKey(kekFile, secretKey)
    }

    fun backendLabel(context: Context): String {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        return prefs.getString(KEY_BACKEND, activeBackend.label) ?: activeBackend.label
    }

    fun zeroize(bytes: ByteArray?) {
        bytes?.fill(0)
    }

    private fun createAndStoreWrappedKey(kekFile: File, secretKey: SecretKey): ByteArray {
        val raw = ByteArray(MASTER_KEY_BYTES)
        SecureRandom().nextBytes(raw)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, secretKey)
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(raw)
        val out = ByteArray(1 + iv.size + ciphertext.size)
        out[0] = iv.size.toByte()
        iv.copyInto(out, 1)
        ciphertext.copyInto(out, 1 + iv.size)
        kekFile.writeBytes(out)
        return raw
    }

    private fun unwrapMasterKey(secretKey: SecretKey, blob: ByteArray): ByteArray {
        require(blob.size > 1 + GCM_IV_LEN + 16) { "Wrapped KEK blob truncated" }
        val ivLen = blob[0].toInt() and 0xff
        require(ivLen in 12..16 && blob.size > 1 + ivLen + 16) { "Invalid GCM IV length" }
        val iv = blob.copyOfRange(1, 1 + ivLen)
        val ciphertext = blob.copyOfRange(1 + ivLen, blob.size)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(GCM_TAG_BITS, iv))
        val plain = cipher.doFinal(ciphertext)
        require(plain.size == MASTER_KEY_BYTES) { "Invalid master key length" }
        return plain
    }

    private fun getOrCreateKeystoreKey(prefs: android.content.SharedPreferences): SecretKey {
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let { existing ->
            val saved = prefs.getString(KEY_BACKEND, null)
            activeBackend = if (saved == SecurityBackend.STRONGBOX.label) {
                SecurityBackend.STRONGBOX
            } else {
                SecurityBackend.TEE
            }
            return existing
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            try {
                val strongBoxKey = generateKey(strongBox = true)
                activeBackend = SecurityBackend.STRONGBOX
                prefs.edit().putString(KEY_BACKEND, activeBackend.label).apply()
                Log.i(TAG, "Generated StrongBox-backed master KEK")
                return strongBoxKey
            } catch (e: Exception) {
                Log.w(TAG, "StrongBox unavailable, falling back to TEE Keystore", e)
            }
        }

        val teeKey = generateKey(strongBox = false)
        activeBackend = SecurityBackend.TEE
        prefs.edit().putString(KEY_BACKEND, activeBackend.label).apply()
        Log.i(TAG, "Generated TEE-backed master KEK")
        return teeKey
    }

    private fun generateKey(strongBox: Boolean): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val builder = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)

        if (strongBox && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            builder.setIsStrongBoxBacked(true)
        }
        generator.init(builder.build())
        return generator.generateKey()
    }
}
