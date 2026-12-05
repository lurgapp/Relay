#!/usr/bin/env bash
# Hook for `openssl-src` (via OPENSSL_SRC_PERL). The NDK clang integrated
# assembler cannot assemble OpenSSL's SM3/SM4 x86_64 perlasm output, so the
# x86_64 Android build (emulator ABI) is configured with `no-asm`.
# ARM targets keep the optimised assembly.
set -euo pipefail

if [[ "${TARGET:-}" == "x86_64-linux-android" && "${1:-}" == "./Configure" ]]; then
  exec perl "$@" no-asm
fi
exec perl "$@"
