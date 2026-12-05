package dev.relay.mesh.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import java.security.KeyPairGenerator
import java.security.Signature
import java.security.spec.NamedParameterSpec

class UpdateVerifierTest {
    private fun generateEd25519Keypair(): Pair<String, java.security.PrivateKey> {
        val kpg = KeyPairGenerator.getInstance("Ed25519")
        kpg.initialize(NamedParameterSpec("Ed25519"))
        val kp = kpg.generateKeyPair()
        val rawPub = kp.public.encoded.takeLast(32).joinToString("") { "%02x".format(it) }
        return rawPub to kp.private
    }

    private fun signManifest(manifest: UpdateManifest, privateKey: java.security.PrivateKey): UpdateManifest {
        val signer = Signature.getInstance("Ed25519")
        signer.initSign(privateKey)
        signer.update(manifest.canonicalSigningBytes())
        val sigHex = signer.sign().joinToString("") { "%02x".format(it) }
        return manifest.copy(signatureEd25519 = sigHex)
    }

    private fun sampleManifest(sigHex: String = "") = UpdateManifest(
        platform = "android",
        packageName = "dev.relay.mesh",
        versionCode = 13,
        versionName = "1.7.0",
        title = "Relay 1.7.0",
        apkUrl = "https://relay.lurg.pro/download/relay-13-abc.apk",
        sha256 = "0".repeat(64),
        sizeBytes = 12_345_678L,
        changelog = listOf("Security hardening"),
        mandatory = false,
        minSupportedVersionCode = 1,
        githubUrl = "https://github.com/lurgapp/Relay/releases/tag/v1.7.0",
        releasedAt = "2026-12-05T12:00:00Z",
        signatureEd25519 = sigHex,
    )

    @Test
    fun embeddedReleaseKeyIsValid32ByteEd25519Key() {
        assertEquals(64, UpdateVerifier.RELEASE_VERIFY_KEY_ED25519.length)
        val manifest = sampleManifest("00".repeat(64))
        assertThrows(SecurityException::class.java) {
            UpdateVerifier.verifyManifest(manifest, verifier = UpdateVerifier::verifyWithJca)
        }
    }

    @Test
    fun validEd25519ManifestSignatureSucceedsAndTamperingFails() {
        val (pubHex, privKey) = generateEd25519Keypair()
        val signed = signManifest(sampleManifest(), privKey)

        UpdateVerifier.verifyManifest(
            manifest = signed,
            publicKeyHex = pubHex,
            verifier = UpdateVerifier::verifyWithJca,
        )

        val tamperedUrl = signed.copy(apkUrl = "https://evil.example/payload.apk")
        assertThrows(SecurityException::class.java) {
            UpdateVerifier.verifyManifest(tamperedUrl, pubHex, UpdateVerifier::verifyWithJca)
        }

        val tamperedSha = signed.copy(sha256 = "f".repeat(64))
        assertThrows(SecurityException::class.java) {
            UpdateVerifier.verifyManifest(tamperedSha, pubHex, UpdateVerifier::verifyWithJca)
        }

        val tamperedVersion = signed.copy(versionCode = 999)
        assertThrows(SecurityException::class.java) {
            UpdateVerifier.verifyManifest(tamperedVersion, pubHex, UpdateVerifier::verifyWithJca)
        }

        val missingSig = signed.copy(signatureEd25519 = "")
        assertThrows(SecurityException::class.java) {
            UpdateVerifier.verifyManifest(missingSig, pubHex, UpdateVerifier::verifyWithJca)
        }
    }
}
