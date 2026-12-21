#!/bin/sh
# Negative/positive test for audit-runtime-boundary.sh. The gate must reject a
# bundle carrying an X server and accept the same bundle without host UI assets.
set -eu
cd "$(dirname "$0")/../.."

tmp=$(mktemp -d "${TMPDIR:-/tmp}/husk-runtime-boundary-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
root="$tmp/root"
mkdir -p "$root/guest-config" \
    "$root/vendor/panvk/zenithblue-26.3.1-universal"
for f in libld.so libc.so.6 husk-ldconfig husk-usermgr husk-su husk-symlinks \
         husk-logd husk-init audio-setup audio-relay audio-capture audio-probe \
         install-husk.sh husk-session.sh husk-session-init.sh guest-config/husk-gpu-defaults.sh \
         guest-config/mksys-net.sh guest-config/services.conf.example \
         vendor/panvk/zenithblue-26.3.1-universal/PROVENANCE.md \
         vendor/panvk/zenithblue-26.3.1-universal/libvulkan_panfrost_newgen.so.gz \
         vendor/panvk/zenithblue-26.3.1-universal/husk-gpu-probe; do
    : > "$root/$f"
done
tar czf "$tmp/valid.tar.gz" -C "$root" .

if ! sh tools/ci/audit-runtime-boundary.sh "$tmp/valid.tar.gz" > "$tmp/valid.out" 2>&1; then
    cat "$tmp/valid.out" >&2
    echo "runtime boundary test: valid bundle was rejected" >&2
    exit 1
fi

cp -R "$root" "$tmp/bad"
: > "$tmp/bad/libXlorie.so"
tar czf "$tmp/bad.tar.gz" -C "$tmp/bad" .
if sh tools/ci/audit-runtime-boundary.sh "$tmp/bad.tar.gz" > "$tmp/bad.out" 2>&1; then
    cat "$tmp/bad.out" >&2
    echo "runtime boundary test: embedded X server was accepted" >&2
    exit 1
fi

# 0.0.43: the loader's GNU-hash resolver must skip SHN_UNDEF entries and keep
# walking the chain. Without this, a Node/libuv object whose first same-name
# symbol is undefined can return a bogus st_value (or 0) and hang at 100% CPU.
find_sym_src=$(sed -n '/unsafe fn find_sym/,/unsafe fn resolve/p' runtime/crates/path-shim/src/boot.rs)
printf '%s\n' "$find_sym_src" | grep -Fq 'let st_shndx = rd2(sp + 6);' || {
    echo "runtime boundary test: find_sym does not read ELF64 st_shndx" >&2
    exit 1
}
printf '%s\n' "$find_sym_src" | grep -Fq 'if st_shndx != 0 {' || {
    echo "runtime boundary test: find_sym does not skip SHN_UNDEF" >&2
    exit 1
}

# 0.0.43/0.0.44: identity registry cleanup unlinks entries the kernel says are
# gone, and 0.0.44 also treats a live PID whose /proc/<pid>/stat starttime no
# longer matches the stored starttime as a reused PID (stale identity). A live
# entry whose starttime cannot be read stays untouched.
ident_src=$(sed -n '/unsafe fn ident_entry_starttime/,/unsafe fn ident_sync/p' runtime/crates/path-shim/src/lib.rs)
for needle in 'proc_starttime' 'SYS_GETDENTS64' 'SYS_KILL_NR' 'r == -(3isize)' 'cur != started' 'SYS_UNLINKAT'; do
    printf '%s\n' "$ident_src" | grep -Fq "$needle" || {
        echo "runtime boundary test: ident_prune contract missing: $needle" >&2
        exit 1
    }
done
ident_pub_src=$(sed -n '/unsafe fn ident_publish/,/unsafe fn ident_entry_starttime/p' runtime/crates/path-shim/src/lib.rs)
for needle in 'proc_starttime(me).unwrap_or(0)'; do
    printf '%s\n' "$ident_pub_src" | grep -Fq "$needle" || {
        echo "runtime boundary test: ident_publish starttime missing: $needle" >&2
        exit 1
    }
done

# 0.0.46: the peer identity cache is a uid/gid lookup cache, not the
# multi-layer path-performance cache. Keying it only by pid lets a reused PID
# inherit the previous process's identity. Its key must include the kernel
# starttime, unverified identities must not enter it, and the old pid-only
# lookup must stay gone.
peer_src=$(sed -n '/unsafe fn ident_from_registry/,/unsafe fn restore_credentials/p' runtime/crates/path-shim/src/lib.rs)
for needle in \
    'static mut PEER_CACHE: [(CInt, u64, u32, u32); PEER_CACHE_SLOTS]' \
    'if pid <= 0 || started == 0 {' \
    'PEER_CACHE[slot] = (pid, started, uid, gid);' \
    'if e.0 == pid && e.1 == started {' \
    'peer_cache_find(pid, started)' \
    'if verified_started != 0 {'; do
    printf '%s\n' "$peer_src" | grep -Fq "$needle" || {
        echo "runtime boundary test: peer identity cache contract missing: $needle" >&2
        exit 1
    }
done
if printf '%s\n' "$peer_src" | grep -Eq 'peer_cache_find\(pid\)'; then
    echo "runtime boundary test: peer identity cache regressed to a pid-only lookup" >&2
    exit 1
fi

echo "runtime boundary test: PASS (negative Xlorie rejected, valid bundle accepted, loader/ident contracts checked)"
