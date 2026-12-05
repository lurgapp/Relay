package dev.relay.mesh.update

import dev.relay.mesh.core.verifyEd25519Signature
import java.security.KeyFactory
import java.security.Signature
import java.security.spec.X509EncodedKeySpec

/**
 * Verifies Ed25519 signatures on release manifests (`update.json`) against the
 * embedded release verification key (`RELEASE_VERIFY_KEY_ED25519`).
 */
object UpdateVerifier {
    /**
     * Pinned Ed25519 release public key (32 bytes, lowercase hex).
     * Never load this key dynamically from the network or manifest.
     */
    const val RELEASE_VERIFY_KEY_ED25519 =
        "37a611d0ee7a9df02e244ca2ab9e90d7da10e6074c670f6489796540cc0d6f02"

    private val X509_ED25519_PREFIX = byteArrayOf(
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65,
        0x70, 0x03, 0x21, 0x00,
    )

    fun verifyManifest(
        manifest: UpdateManifest,
        publicKeyHex: String = RELEASE_VERIFY_KEY_ED25519,
        verifier: (publicKey: ByteArray, message: ByteArray, signature: ByteArray) -> Boolean = ::defaultVerifyEd25519,
    ) {
        val publicKey = decodeHexFixed(publicKeyHex, 32)
            ?: throw SecurityException("Встроенный публичный ключ релизов повреждён")
        val signatureHex = manifest.signatureEd25519.trim()
        if (signatureHex.isEmpty()) {
            throw SecurityException("Манифест обновлений не содержит подписи Ed25519")
        }
        val signature = decodeHexFixed(signatureHex, 64)
            ?: throw SecurityException("Некорректный формат подписи Ed25519 манифеста")
        val message = manifest.canonicalSigningBytes()
        val ok = runCatching { verifier(publicKey, message, signature) }.getOrDefault(false)
        if (!ok) {
            throw SecurityException("Подпись Ed25519 манифеста обновлений недействительна")
        }
    }

    internal fun defaultVerifyEd25519(
        publicKey: ByteArray,
        message: ByteArray,
        signature: ByteArray,
    ): Boolean {
        return try {
            verifyEd25519Signature(publicKey, message, signature)
        } catch (_: UnsatisfiedLinkError) {
            // Pure-JVM unit tests do not load the Android .so; fall back to JCA Ed25519 (JDK 15+).
            verifyWithJca(publicKey, message, signature)
        }
    }

    internal fun verifyWithJca(
        publicKey: ByteArray,
        message: ByteArray,
        signature: ByteArray,
    ): Boolean {
        if (publicKey.size != 32 || signature.size != 64) return false
        val x509 = X509_ED25519_PREFIX + publicKey
        val key = KeyFactory.getInstance("Ed25519").generatePublic(X509EncodedKeySpec(x509))
        val sig = Signature.getInstance("Ed25519")
        sig.initVerify(key)
        sig.update(message)
        return sig.verify(signature)
    }

    private fun decodeHexFixed(hex: String, expectedBytes: Int): ByteArray? {
        val normalized = hex.trim()
        if (normalized.length != expectedBytes * 2) return null
        val out = ByteArray(expectedBytes)
        for (i in 0 until expectedBytes) {
            val hi = normalized[i * 2].digitToIntOrNull(16) ?: return null
            val lo = normalized[i * 2 + 1].digitToIntOrNull(16) ?: return null
            out[i] = ((hi shl 4) or lo).toByte()
        }
        return out
    }
}
