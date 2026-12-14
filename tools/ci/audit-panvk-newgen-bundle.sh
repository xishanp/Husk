#!/bin/sh
# Release gate for the universal Mali kbase PanVK snapshot.
set -eu
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
V="$ROOT/vendor/panvk/zenithblue-26.3.1-universal"
PROBE="$ROOT/tools/husk-gpu-probe/husk-gpu-probe"

fail() { echo "panvk newgen: FAIL: $*" >&2; exit 1; }
[ -d "$V" ] || fail "missing $V"
[ -f "$V/SHA256SUMS" ] || fail "missing SHA256SUMS"
[ -f "$V/PROVENANCE.md" ] || fail "missing PROVENANCE.md"
[ -f "$V/husk_panvk_newgen.json" ] || fail "missing ICD manifest"
[ -f "$PROBE" ] || fail "missing husk-gpu-probe binary"

if command -v sha256sum >/dev/null 2>&1; then
    digest() { sha256sum "$1" | cut -d' ' -f1; }
    stream_digest() { sha256sum | cut -d' ' -f1; }
else
    digest() { shasum -a 256 "$1" | cut -d' ' -f1; }
    stream_digest() { shasum -a 256 | cut -d' ' -f1; }
fi

check_file() {
    check_rel=$1
    check_want=$2
    check_have=$(digest "$V/$check_rel")
    [ "$check_have" = "$check_want" ] || fail "$check_rel sha256 $check_have != $check_want"
}

check_gz() {
    gz_rel=$1
    gz_want=$2
    raw_want=$3
    check_file "$gz_rel.gz" "$gz_want"
    gz_have=$(gzip -dc "$V/$gz_rel.gz" | stream_digest)
    [ "$gz_have" = "$raw_want" ] || fail "$gz_rel decompressed sha256 $gz_have != $raw_want"
}

check_file "libvulkan_panfrost_newgen.so.gz" "d570f0e544609fad3587fafcc0b950d0ba60458d10c3fb221e3b614dd7e05b00"
have=$(gzip -dc "$V/libvulkan_panfrost_newgen.so.gz" | stream_digest)
[ "$have" = "063bcf0cacd6605458f01530e7fc4f4de43cda7d7a995d9518e1a6e38f5d0db6" ] \
    || fail "universal driver decompressed sha256 $have is wrong"

check_gz "libSPIRV-Tools.so" \
    "15e852a990712c29f95a67a3734cdecb1db998427d6d5c13e37baaea1260cb6c" \
    "079f334481513a281b73d982e019a98bf33cf733748acc10babe7ecc5230216c"
check_gz "libwayland-client.so.0" \
    "e259cacc6697ef17112ef3d0583caa34e4a999dd61868b991e754b548ebea033" \
    "71579a32aec5488db877ac97cef27b5e2abe5839c8aaba7747ea843d1bcdec11"
check_gz "libxcb-dri3.so.0" \
    "fd86befea3190646e2116d74180f28d1a32b5c7180fa81a911b341a3e83a9d9d" \
    "4570e7ca83e089c71372812b736b4af3a11dfe1921ed9e0226a2bc520dc953b9"
check_gz "libxcb-present.so.0" \
    "0a2434835dc6ba71fae689fe1918b21f839b16202f51738a0b46c7ae51aa0af1" \
    "b0f5da60c75def9f56d66fbc471e6da0416679d3fb137774001c30d4f4b0c706"

check_file "husk_panvk_newgen.json" "a1d9852720bee373aa8f301cfb9f8deaafaf3c596844edccf7ce97019c5acc3e"
grep -q '"library_path"[[:space:]]*:[[:space:]]*"/usr/lib/aarch64-linux-gnu/libvulkan_panfrost_newgen.so"' \
    "$V/husk_panvk_newgen.json" || fail "ICD library_path is wrong"
grep -q '"api_version"[[:space:]]*:[[:space:]]*"1.4.363"' \
    "$V/husk_panvk_newgen.json" || fail "ICD api_version is wrong"

have=$(digest "$PROBE")
[ "$have" = "0958212591e69982d76b0a2ad55ae05afb69f9b1383fb8f766dd4526dd4086c9" ] \
    || fail "probe sha256 $have is wrong"

echo "panvk newgen: PASS (driver 063bcf0c, probe 09582125)"
