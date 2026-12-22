#!/bin/bash
# Does the in-loader SIGSYS handler work as a fallback?
#
# Android's app seccomp policy uses SECCOMP_RET_TRAP on this ROM.  Direct raw
# `svc #0` calls prove both modes without relying on glibc:
#
#   NR_SIGSYS=log    -> every trap dies with 128+31 = 159, for diagnosis
#   NR_SIGSYS=table  -> documented optional fallbacks return -ENOSYS (-38);
#                       unknown seccomp-denied syscalls return -EPERM (-1) and
#                       the process lives (normalising RET_TRAP to RET_ERRNO)
#   (the retired `enosys` value is deliberately ignored and selects table mode)
#
# RMX3357 traps set_robust_list/rseq and old credential calls such as
# setfsuid/setfsgid/setgroups. The first pair exercises the ENOSYS table; the
# credential calls exercise the universal EPERM fallback in the final 0.0.49 update.
#
# Note: getrandom(2) is NOT trapped here (measured: it returns 8 bytes), which
# corrects a claim in evidence/16 - the temp-name code uses auxv AT_RANDOM
# anyway, but the reason given there was wrong.
cd /tmp
cat > sys.c <<'C'
#include <errno.h>
#include <stdio.h>
#include <sys/syscall.h>
#include <unistd.h>

static long raw_svc(long nr) {
    register long x0 __asm__("x0") = 0;
    register long x1 __asm__("x1") = 0;
    register long x2 __asm__("x2") = 0;
    register long x3 __asm__("x3") = 0;
    register long x4 __asm__("x4") = 0;
    register long x5 __asm__("x5") = 0;
    register long x8 __asm__("x8") = nr;
    __asm__ volatile("svc #0"
                     : "+r"(x0)
                     : "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x5), "r"(x8)
                     : "memory");
    return x0;
}

static int probe(const char *name, long nr, long want) {
    long r = raw_svc(nr);
    printf("%-16s nr=%ld -> %ld %s\n", name, nr, r,
           r == want ? "=expected" : "(unexpected)");
    fflush(stdout);
    return r == want ? 0 : 1;
}
int main(void) {
    int rc = 0;
    rc |= probe("set_robust_list", 99, -ENOSYS);
    rc |= probe("rseq", 293, -ENOSYS);
    rc |= probe("setfsuid", 151, -EPERM);
    rc |= probe("setfsgid", 152, -EPERM);
    rc |= probe("setgroups", 159, -EPERM);
    printf("survived all\n");
    return rc;
}
C
gcc -O2 -o sys sys.c || exit 1
./sys; rc=$?
echo "rc=$rc  (159 = 128+SIGSYS, i.e. the trap was not handled)"
