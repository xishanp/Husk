#!/bin/bash
# Does the in-loader SIGSYS handler work as a fallback?
#
# Android's app seccomp policy answers a few *optional* syscalls with
# SECCOMP_RET_TRAP. This ROM's policy at least covers set_robust_list(99) and
# rseq(293) (evidence/14: glibc's own startup calls them and dies without the
# build-time nop). A direct call proves both modes without relying on glibc:
#
#   NR_SIGSYS=log    -> the process must die with 128+31 = 159, nothing else
#   NR_SIGSYS=table  -> known optional calls return -ENOSYS (-38) and the process lives
#   (the retired `enosys` value is deliberately ignored and also selects table mode)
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

static int probe(const char *name, long nr) {
    long r = raw_svc(nr);
    printf("%-16s nr=%ld -> %ld %s\n", name, nr, r,
           r == -ENOSYS ? "=ENOSYS (safe table answer)" : "(unexpected)");
    fflush(stdout);
    return r == -ENOSYS ? 0 : 1;
}
int main(void) {
    int rc = 0;
    rc |= probe("set_robust_list", SYS_set_robust_list);
    rc |= probe("rseq", SYS_rseq);
    printf("survived both\n");
    return rc;
}
C
gcc -O2 -o sys sys.c || exit 1
./sys; rc=$?
echo "rc=$rc  (159 = 128+SIGSYS, i.e. the trap was not handled)"
