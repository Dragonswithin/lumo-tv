// Use the release's own marshal format and bytecode compiler inside the lab.
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>

static void *library;

static void *symbol(const char *name) {
    void *address = dlsym(library, name);
    if (!address) {
        fprintf(stderr, "Missing CPython symbol %s\n", name);
        exit(2);
    }
    return address;
}

int main(void) {
    library = dlopen("/lab/libpython2.7.so.1.0", RTLD_NOW | RTLD_GLOBAL);
    if (!library) {
        fprintf(stderr, "%s\n", dlerror());
        return 2;
    }
    *(int *)symbol("Py_NoSiteFlag") = 1;
    *(int *)symbol("Py_IgnoreEnvironmentFlag") = 1;
    *(int *)symbol("Py_FrozenFlag") = 1;
    ((void (*)(char *))symbol("Py_SetPythonHome"))("/lab");
    ((void (*)(void))symbol("Py_Initialize"))();
    int status = ((int (*)(const char *))symbol("PyRun_SimpleString"))(
        "execfile('/lab/bench.py')");
    ((void (*)(void))symbol("Py_Finalize"))();
    return status ? 1 : 0;
}
