#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE="$ROOT/relay-core"
ANDROID="$ROOT/relay-android"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "${ANDROID_NDK_HOME:-}" && ( -z "$SDK" || ! -d "$SDK" ) ]]; then
  echo "Android SDK not found. Set ANDROID_HOME or ANDROID_SDK_ROOT (or ANDROID_NDK_HOME directly)." >&2
  exit 1
fi
NDK="${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1 || true)}"

if [[ -z "${NDK:-}" || ! -d "$NDK" ]]; then
  echo "Android NDK not found. Set ANDROID_NDK_HOME." >&2
  exit 1
fi

export ANDROID_NDK_HOME="$NDK"
export PATH="$HOME/.cargo/bin:$PATH"
# SQLCipher links a vendored OpenSSL; see the wrapper for the x86_64 no-asm hook.
export OPENSSL_SRC_PERL="$ROOT/scripts/openssl-perl-wrapper.sh"

command -v cargo >/dev/null || { echo "cargo is required" >&2; exit 1; }
command -v cargo-ndk >/dev/null || { echo "cargo-ndk is required: cargo install cargo-ndk" >&2; exit 1; }

rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android

cd "$CORE"
cargo ndk \
  -t arm64-v8a \
  -t armeabi-v7a \
  -t x86_64 \
  -o "$ANDROID/app/src/main/jniLibs" \
  build --release

# Kotlin bindings are generated from the built cdylib. This is deterministic
# for a given relay-core revision and keeps the Android DTOs in lockstep.
cargo build --features cli
mkdir -p "$ANDROID/app/src/main/java"
./target/debug/uniffi-bindgen generate \
  --library target/debug/librelay_core.so \
  --language kotlin \
  --out-dir "$ANDROID/app/src/main/java" \
  --no-format


echo "Relay native libraries and Kotlin bindings are up to date."
