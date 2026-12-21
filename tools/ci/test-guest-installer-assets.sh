#!/bin/sh
# Regression guard for LinuxHub issue #21: the VA asset hash in the installer
# and SHA256SUMS must match the shipped binary, and the installer must redirect
# both Ubuntu ldconfig entry points without relying on a single binary name.
set -eu
cd "$(dirname "$0")/../.."

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

actual=$(sha256_file vendor/va/husk_drv_video.so)
expected=c8e9a7348f049381d6205e5a17aeda30630e4a0a2bc6e9c18958e11d2fd16567
[ "$actual" = "$expected" ] || {
    echo "guest installer assets: husk_drv_video.so is $actual, expected $expected" >&2
    exit 1
}

grep -Fqx "$expected  husk_drv_video.so" vendor/va/SHA256SUMS || {
    echo "guest installer assets: vendor/va/SHA256SUMS does not match the shipped driver" >&2
    exit 1
}
grep -Fq "$expected" tools/guest/install-husk.sh || {
    echo "guest installer assets: install-husk.sh has a stale VA expected hash" >&2
    exit 1
}
if grep -Fq 64790599ee0242375b6a32ea1d8012c8d91eba1baa8aba9539814953bc9dd00f \
    tools/guest/install-husk.sh vendor/va/SHA256SUMS; then
    echo "guest installer assets: stale VA hash still present" >&2
    exit 1
fi

installer=tools/guest/install-husk.sh
grep -Fq 'for _ldc_name in ldconfig ldconfig.real' "$installer" || {
    echo "guest installer assets: ldconfig.real is not handled" >&2
    exit 1
}
grep -Fq 'dpkg-divert --local --no-rename' "$installer" || {
    echo "guest installer assets: dpkg diversion is missing" >&2
    exit 1
}
grep -Fq '/usr/sbin/husk-ldconfig' "$installer" || {
    echo "guest installer assets: wrapper does not target husk-ldconfig" >&2
    exit 1
}
grep -Fq 'husk-init' "$installer" && \
grep -Fq 'guest-config/services.conf.example' "$installer" && \
grep -Fq 'kept existing /etc/husk/services.conf' "$installer" && \
grep -Fq 'husk-session-init.sh' "$installer" || {
    echo "guest installer assets: session supervisor install/upgrade path is missing" >&2
    exit 1
}
grep -Fq '"$_up_dest"|"$_up_dest"/*|"$HERE/libld.so"|"$_up_out/libld.so"|*/husk/libld.so' "$installer" || {
    echo "guest installer assets: live-upgrade guard misses a running tree" >&2
    exit 1
}

standalone=tools/guest-config/install-ldconfig.sh
grep -Fq 'dpkg-divert --local --no-rename' "$standalone" || {
    echo "guest installer assets: standalone install-ldconfig.sh lacks dpkg diversion" >&2
    exit 1
}
grep -Fq 'NR_ROOTFS=' "$standalone" || {
    echo "guest installer assets: standalone diversion must run through the guest loader" >&2
    exit 1
}

echo "guest installer assets: PASS (VA hash + ldconfig diversion + supervisor upgrade path)"
