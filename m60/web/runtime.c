// SPDX-License-Identifier: GPL-2.0-or-later
// One ARM process for one document. No QuickJS shell, std, os, loader,
// network, graphics or native app callbacks. The parent owns the display.
#include "quickjs.h"
#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <unistd.h>
#include <sys/resource.h>
#ifdef LUMO_GUEST
#include <grp.h>
#include <sys/prctl.h>
#endif

static const char document[] =
#include "document.h"
;

static int transfer(void *ptr, size_t n, int send)
{
    unsigned char *p = ptr;
    while (n) {
        ssize_t done = send ? write(0, p, n) : read(0, p, n);
        if (done < 0 && errno == EINTR) continue;
        if (done <= 0) return 0;
        p += done;
        n -= done;
    }
    return 1;
}

static int restrict_process(void)
{
#ifdef LUMO_GUEST
    // Static runtime. Drop privileges and all filesystem access before
    // reading a single byte from the document channel.
    if (getppid() != 1 || chroot("/empty") || chdir("/") ||
        setgroups(0, NULL) || setgid(65534) || setuid(65534) ||
        prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)) return 0;
#endif
    struct rlimit files = {3, 3}, space = {32 << 20, 32 << 20};
    return !setrlimit(RLIMIT_NOFILE, &files) && !setrlimit(RLIMIT_AS, &space);
}

int main(void)
{
    if (!restrict_process()) return 1;
    JSRuntime *rt = JS_NewRuntime();
    if (!rt) return 1;
    JS_SetMemoryLimit(rt, 6 << 20);
    JS_SetMaxStackSize(rt, 256 << 10);
    JSContext *ctx = JS_NewContext(rt);
    if (!ctx) return 1;
    JSValue run = JS_Eval(ctx, document, sizeof(document)-1, "document.js", JS_EVAL_TYPE_GLOBAL);
    if (!JS_IsFunction(ctx, run)) return 1;
    static char message[65537];
    uint32_t n;
    // Both targets are little-endian. The parent's socket has a separate
    // deadline, including for startup and malformed or unfinished frames.
    while (transfer(&n, sizeof n, 0)) {
        if (!n || n >= sizeof message || !transfer(message, n, 0)) return 1;
        message[n] = '\0';
        alarm(2);
        JSValue event = JS_ParseJSON(ctx, message, n, "request");
        if (JS_IsException(event)) return 1;
        JSValue output = JS_Call(ctx, run, JS_UNDEFINED, 1, &event);
        JS_FreeValue(ctx, event);
        if (!JS_IsString(output)) return 1;
        size_t len;
        const char *reply = JS_ToCStringLen(ctx, &len, output);
        if (!reply || !len || len > 8192) return 1;
        n = (uint32_t)len;
        if (!transfer(&n, sizeof n, 1) || !transfer((void *)reply, n, 1)) return 1;
        JS_FreeCString(ctx, reply);
        JS_FreeValue(ctx, output);
        alarm(0);
    }
    JS_FreeValue(ctx, run);
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    return 0;
}
