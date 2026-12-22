/*
 * Fixture shared object for the dlmopen namespace check in runtime-probe.
 *
 * The point is the PLT call to open(2): this object is loaded with
 * dlmopen(LM_ID_NEWLM, ...), so it lives in a non-base link-map chain. Without
 * nr_repatch_handle() its GOT slot still points at the private libc copy of
 * that namespace and "/root/..." is handed to the host kernel verbatim
 * (ENOENT). With the namespace repatch the slot points at the shim and the
 * path is resolved inside the guest root.
 */
#include <fcntl.h>
#include <stdio.h>
#include <unistd.h>

int husk_fixture_read(const char *path, char *buf, int cap)
{
    int fd = open(path, O_RDONLY);
    if (fd < 0)
        return -1;
    ssize_t n = read(fd, buf, (size_t)cap);
    close(fd);
    return (int)n;
}

int husk_fixture_fopen_read(const char *path, char *buf, int cap)
{
    FILE *f = fopen(path, "r");
    if (f == NULL)
        return -1;
    int n = (int)fread(buf, 1, (size_t)cap, f);
    fclose(f);
    return n;
}
