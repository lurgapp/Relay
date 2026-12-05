package dev.relay.mesh.update

import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

data class UpdateManifest(
    val platform: String,
    val packageName: String,
    val versionCode: Int,
    val versionName: String,
    val title: String,
    val apkUrl: String,
    val sha256: String,
    val sizeBytes: Long,
    val changelog: List<String>,
    val mandatory: Boolean,
    val minSupportedVersionCode: Int,
    val githubUrl: String?,
    val releasedAt: String?,
    val signatureEd25519: String,
) {
    fun canonicalSigningBytes(): ByteArray {
        val out = ByteArrayOutputStream()
        out.write("relay-update-manifest-v1".toByteArray(Charsets.UTF_8))
        writeLenPrefixed(out, platform)
        writeLenPrefixed(out, packageName)
        writeLenPrefixed(out, versionCode.toString())
        writeLenPrefixed(out, versionName)
        writeLenPrefixed(out, title)
        writeLenPrefixed(out, apkUrl)
        writeLenPrefixed(out, sha256.lowercase())
        writeLenPrefixed(out, sizeBytes.toString())
        writeLenPrefixed(out, minSupportedVersionCode.toString())
        writeLenPrefixed(out, if (mandatory) "true" else "false")
        writeLenPrefixed(out, githubUrl.orEmpty())
        writeLenPrefixed(out, releasedAt.orEmpty())
        writeLenPrefixed(out, changelog.size.toString())
        for (item in changelog) {
            writeLenPrefixed(out, item)
        }
        return out.toByteArray()
    }

    companion object {
        private fun writeLenPrefixed(out: ByteArrayOutputStream, value: String) {
            val bytes = value.toByteArray(Charsets.UTF_8)
            out.write(ByteBuffer.allocate(4).putInt(bytes.size).array())
            out.write(bytes)
        }

        fun parse(json: String): UpdateManifest {
            val root = JSONObject(json)
            val changelog = buildList {
                root.optJSONArray("changelog")?.let { array ->
                    for (index in 0 until array.length()) {
                        array.optString(index).takeIf { it.isNotBlank() }?.let(::add)
                    }
                }
            }
            return UpdateManifest(
                platform = root.optString("platform", "android"),
                packageName = root.getString("package_name"),
                versionCode = root.getInt("version_code"),
                versionName = root.getString("version_name"),
                title = root.optString("title", "Relay ${root.optString("version_name")}"),
                apkUrl = root.getString("apk_url"),
                sha256 = root.getString("sha256").lowercase(),
                sizeBytes = root.optLong("size_bytes", 0L),
                changelog = changelog,
                mandatory = root.optBoolean("mandatory", false),
                minSupportedVersionCode = root.optInt("minimum_supported_version_code", 0),
                githubUrl = root.optString("github_url").takeIf { it.isNotBlank() },
                releasedAt = root.optString("released_at").takeIf { it.isNotBlank() },
                signatureEd25519 = root.optString("signature_ed25519", "").trim().lowercase(),
            )
        }
    }
}
