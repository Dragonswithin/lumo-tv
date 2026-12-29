// SPDX-License-Identifier: GPL-2.0-or-later
// Compare the tree of filter.c with the same rules as a plain list. Every
// call number must get the same answer, and the usual calls must be cheap.
// Runs on the PC. The filters are exported and interpreted, never loaded.
#define _GNU_SOURCE
#include <assert.h>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <seccomp.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

static int level;
static struct sock_filter code[2][4096];
static size_t length[2];

static int set_level(scmp_filter_ctx c, enum scmp_filter_attr attr, uint32_t value) {
    assert(attr == SCMP_FLTATR_CTL_OPTIMIZE && value == 2);
    // The setting is wanted only for the tree. One is the library's default.
    return seccomp_attr_set(c, attr, level ? value : 1);
}
static int keep(scmp_filter_ctx c) {
    int fd = memfd_create("filter", MFD_CLOEXEC);
    assert(fd >= 0 && seccomp_export_bpf(c, fd) == 0);
    ssize_t n = pread(fd, code[level], sizeof code[level], 0);
    assert(n > 0 && (size_t)n < sizeof code[level] && n % sizeof(struct sock_filter) == 0);
    length[level] = n / sizeof(struct sock_filter);
    close(fd);
    return 0;
}
#define seccomp_attr_set set_level
#define seccomp_load keep
#include "filter.c"
#undef seccomp_attr_set
#undef seccomp_load

// The instructions that libseccomp emits, on one call of the native machine.
static unsigned answer(int which, const struct seccomp_data *d, unsigned *steps) {
    unsigned a = 0, m[BPF_MEMWORDS] = {0};
    for (size_t i = 0; i < length[which]; i++) {
        const struct sock_filter *f = &code[which][i];
        ++*steps;
        switch (f->code) {
        case BPF_LD | BPF_W | BPF_ABS:
            assert(f->k + 4 <= sizeof *d);
            memcpy(&a, (const char *)d + f->k, 4);
            break;
        case BPF_LD | BPF_MEM: a = m[f->k]; break;
        case BPF_ST: m[f->k] = a; break;
        case BPF_ALU | BPF_AND | BPF_K: a &= f->k; break;
        case BPF_JMP | BPF_JA: i += f->k; break;
        case BPF_JMP | BPF_JEQ | BPF_K: i += a == f->k ? f->jt : f->jf; break;
        case BPF_JMP | BPF_JGT | BPF_K: i += a > f->k ? f->jt : f->jf; break;
        case BPF_JMP | BPF_JGE | BPF_K: i += a >= f->k ? f->jt : f->jf; break;
        case BPF_RET | BPF_K: return f->k;
        default: assert(!"unexpected instruction");
        }
    }
    assert(!"no answer");
    return 0;
}

static unsigned compare(int number, unsigned long long first, unsigned long long second,
                        unsigned steps[2]) {
    struct seccomp_data d = {.nr = number, .arch = seccomp_arch_native(), .args = {first, second}};
    unsigned list = answer(0, &d, &steps[0]), tree = answer(1, &d, &steps[1]);
    assert(list == tree);
    d.arch ^= 1; // Another kind of machine must be refused by both.
    unsigned unused = 0;
    assert(answer(0, &d, &unused) == answer(1, &d, &unused));
    assert(answer(1, &d, &unused) != SECCOMP_RET_ALLOW);
    return tree;
}

int main(void) {
    for (int online = 0; online < 2; online++) {
        for (level = 0; level < 2; level++)
            assert(constrain(online) == 0);
        unsigned all[2] = {0}, allowed = 0;
        for (int number = -1; number < 1024; number++)
            allowed += compare(number, 0, 0, all) == SECCOMP_RET_ALLOW;
        assert(allowed > 150 && all[1] < all[0]);

        // The rules that look at arguments decide the reach of a page.
        const int families[] = {0, AF_UNIX, AF_INET, AF_INET6, AF_NETLINK, AF_PACKET};
        const int types[] = {SOCK_STREAM, SOCK_DGRAM, SOCK_RAW, SOCK_STREAM | SOCK_CLOEXEC};
        for (size_t f = 0; f < sizeof families / sizeof *families; f++)
            for (size_t t = 0; t < sizeof types / sizeof *types; t++) {
                int family = families[f], type = types[t];
                int ip = (family == AF_INET || family == AF_INET6) && (type & 0xf) != SOCK_RAW;
                int expected = family == AF_UNIX || (online && ip);
                assert((compare(SCMP_SYS(socket), family, type, all) == SECCOMP_RET_ALLOW) ==
                       expected);
            }
        assert(compare(SCMP_SYS(clone), CLONE_VM | CLONE_THREAD, 0, all) == SECCOMP_RET_ALLOW);
        assert(compare(SCMP_SYS(clone), CLONE_NEWUSER, 0, all) != SECCOMP_RET_ALLOW);
        assert(compare(SCMP_SYS(ptrace), 0, 0, all) != SECCOMP_RET_ALLOW);

        const int usual[] = {SCMP_SYS(clock_gettime), SCMP_SYS(futex), SCMP_SYS(read),
                             SCMP_SYS(write), SCMP_SYS(sendmsg), SCMP_SYS(recvmsg)};
        unsigned steps[2] = {0};
        size_t n = sizeof usual / sizeof *usual;
        for (size_t i = 0; i < n; i++)
            assert(compare(usual[i], 0, 0, steps) == SECCOMP_RET_ALLOW);
        assert(steps[1] / n <= 24);
        printf("%s filter: %u of 1025 calls, usual call %zu steps as a list, %zu as a tree\n",
               online ? "network" : "page", allowed, steps[0] / n, steps[1] / n);
    }
    return 0;
}
