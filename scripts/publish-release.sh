#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APK="${1:-$ROOT/relay-android/app/build/outputs/apk/release/app-release.apk}"
HOST="${RELAY_HOST:-root@89.125.56.225}"
KEY="${RELAY_SSH_KEY:-$HOME/.ssh/lurg_deploy_ed25519}"
ANDROID_HOME="${ANDROID_HOME:-$HOME/storage/AndroidSdk}"
BUILD_TOOLS="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)"
: "${RELAY_VERSION_CODE:?Set RELAY_VERSION_CODE (e.g. 1)}"
: "${RELAY_VERSION_NAME:?Set RELAY_VERSION_NAME (e.g. 1.0.0)}"
: "${RELAY_CHANGELOG_FILE:=$ROOT/CHANGELOG.md}"
: "${RELAY_RELEASE_SIGNING_KEY:?Set RELAY_RELEASE_SIGNING_KEY to path of Ed25519 signing PEM}"

test -s "$APK"
SHA="$(sha256sum "$APK" | awk '{print $1}')"
SIZE="$(stat -c%s "$APK")"
"$BUILD_TOOLS/apksigner" verify "$APK" >/dev/null
BADGING_ALL="$("$BUILD_TOOLS/aapt" dump badging "$APK")"
BADGING="${BADGING_ALL%%$'\n'*}"
CODE="$(printf '%s\n' "$BADGING" | sed -n "s/.*versionCode='\([^']*\)'.*/\1/p")"
NAME="$(printf '%s\n' "$BADGING" | sed -n "s/.*versionName='\([^']*\)'.*/\1/p")"
[[ "$CODE" == "$RELAY_VERSION_CODE" && "$NAME" == "$RELAY_VERSION_NAME" ]] || {
  echo "APK metadata ($NAME/$CODE) differs from RELAY_VERSION_*" >&2; exit 1;
}
IMMUTABLE="relay-$CODE-$SHA.apk"
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
python3 - "$WORK/update.json" "$APK" "$SHA" "$SIZE" "$CODE" "$NAME" "$RELAY_CHANGELOG_FILE" "$RELAY_RELEASE_SIGNING_KEY" "$WORK" <<'PY'
import json, os, struct, subprocess, sys
from datetime import datetime, timezone
from pathlib import Path
out, apk, sha, size, code, name, changelog, signing_key, work = sys.argv[1:]
lines = [line.strip(" -") for line in Path(changelog).read_text().splitlines() if line.strip().startswith("- ")]
manifest = {
    "platform": "android",
    "package_name": "dev.relay.mesh",
    "version_code": int(code),
    "version_name": name,
    "title": f"Relay {name}",
    "apk_url": f"https://relay.lurg.pro/download/relay-{int(code)}-{sha}.apk",
    "sha256": sha,
    "size_bytes": int(size),
    "minimum_supported_version_code": 1,
    "mandatory": False,
    "changelog": lines[:8],
    "github_url": f"https://github.com/lurgapp/Relay/releases/tag/v{name}",
    "released_at": datetime.now(timezone.utc).isoformat(),
}

def len_prefixed(val: str) -> bytes:
    raw = val.encode("utf-8")
    return struct.pack(">I", len(raw)) + raw

canonical = bytearray(b"relay-update-manifest-v1")
for field in [
    manifest["platform"],
    manifest["package_name"],
    str(manifest["version_code"]),
    manifest["version_name"],
    manifest["title"],
    manifest["apk_url"],
    manifest["sha256"].lower(),
    str(manifest["size_bytes"]),
    str(manifest["minimum_supported_version_code"]),
    "true" if manifest["mandatory"] else "false",
    manifest.get("github_url") or "",
    manifest.get("released_at") or "",
    str(len(manifest["changelog"])),
    *manifest["changelog"],
]:
    canonical.extend(len_prefixed(field))

payload_path = os.path.join(work, "manifest.canonical")
sig_path = os.path.join(work, "manifest.sig")
Path(payload_path).write_bytes(bytes(canonical))
subprocess.run(
    ["openssl", "pkeyutl", "-sign", "-inkey", signing_key, "-rawin", "-in", payload_path, "-out", sig_path],
    check=True,
)
pub_path = os.path.join(work, "release_pub.pem")
subprocess.run(["openssl", "pkey", "-in", signing_key, "-pubout", "-out", pub_path], check=True)
subprocess.run(
    ["openssl", "pkeyutl", "-verify", "-pubin", "-inkey", pub_path, "-rawin", "-in", payload_path, "-sigfile", sig_path],
    check=True,
)
manifest["signature_ed25519"] = Path(sig_path).read_bytes().hex()
Path(out).write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n")
PY
RELICATE="ssh -i $KEY -o BatchMode=yes"
scp -i "$KEY" "$APK" "$HOST:/opt/lurg/releases/$IMMUTABLE.new"
scp -i "$KEY" "$WORK/update.json" "$HOST:/opt/lurg/releases/relay-update.json.new"
scp -i "$KEY" "$APK" "$HOST:/opt/lurg/releases/relay-latest.apk.new"
$RELICATE "$HOST" "set -e
mv /opt/lurg/releases/$IMMUTABLE.new /opt/lurg/releases/$IMMUTABLE
mv /opt/lurg/releases/relay-latest.apk.new /opt/lurg/releases/relay-latest.apk
mv /opt/lurg/releases/relay-update.json.new /opt/lurg/releases/relay-update.json
chmod 644 /opt/lurg/releases/$IMMUTABLE /opt/lurg/releases/relay-latest.apk /opt/lurg/releases/relay-update.json"
curl --fail --silent --show-error "https://relay.lurg.pro/update.json?check=$SHA" -o "$WORK/public.json"
python3 - "$WORK/public.json" "$SHA" <<'PY'
import json, sys
manifest = json.load(open(sys.argv[1]))
assert manifest["sha256"] == sys.argv[2], "public SHA-256 mismatch"
assert len(manifest.get("signature_ed25519", "")) == 128, "public Ed25519 signature missing"
print("published", manifest["version_name"], manifest["sha256"], manifest["signature_ed25519"][:16])
PY
echo "Site: https://relay.lurg.pro/download/relay-latest.apk"
echo "GH:   gh release create v$NAME '$APK#Relay $NAME' --title 'Relay $NAME' --notes-file '$RELAY_CHANGELOG_FILE'"
