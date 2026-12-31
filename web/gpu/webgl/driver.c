// SPDX-License-Identifier: GPL-2.0-or-later
// Loads the TV's graphics driver, libMali.so, into a process with the C library of Web Engine
// (glibc 2.44).
//
// The loader of that C library refuses the file for two formal reasons. It has packed relocations
// (DT_RELR) without naming the version of glibc that knows them, and it asks for a stack that may
// run code. Nothing in it needs either. So this file does the work of a loader for this one
// library: map the segments, fill in addresses, run the start functions. The file on the TV is only
// read, and no changed copy of it exists anywhere.
//
// The driver was built for DirectFB. liblumo_window.so (../window) answers those calls and the
// question about the screen memory. All other functions come from the C library of the process, in
// exactly the version that the driver asks for. The driver finds its own functions first. That
// matters because front.c exports the same names.
//
// Called once, before any other thread exists. The library stays until the process ends.
// Everything here is the public format of ELF files and of relocations on 32-bit ARM.
#define _GNU_SOURCE
#include "driver.h"
#include <dlfcn.h>
#include <elf.h>
#include <fcntl.h>
#include <link.h>
#include <pthread.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#ifndef DT_RELR
#define DT_RELRSZ 35
#define DT_RELR 36
#endif
enum { PAGE = 4096, MOST_SEGMENTS = 16, MOST_PIECES = 1024 };

static uint8_t *base;
static const Elf32_Sym *symbols;
static const char *strings;
static const Elf32_Half *versions;
static const Elf32_Verneed *needs;
static const uint32_t *hashes;
static void *window;
// Any thread of the driver may map memory. Its offsets have 32 bits.
static struct piece pieces[MOST_PIECES];
static unsigned piece_count;
static pthread_mutex_t pieces_lock = PTHREAD_MUTEX_INITIALIZER;

static uint32_t down(uint32_t at) { return at & ~(uint32_t)(PAGE - 1); }
static uint32_t up(uint32_t at) { return down(at + PAGE - 1); }

// The table of the names, as the GNU linker writes it.
static const Elf32_Sym *own(const char *name) {
    uint32_t hash = 5381;
    for (const uint8_t *c = (const uint8_t *)name; *c; c++)
        hash = hash * 33 + *c;
    uint32_t count = hashes[0], first = hashes[1], words = hashes[2], shift = hashes[3];
    const uint32_t *filter = hashes + 4, *buckets = filter + words, *chain = buckets + count;
    uint32_t word = filter[hash / 32 % words];
    if (!(word >> hash % 32 & word >> (hash >> shift) % 32 & 1))
        return NULL;
    uint32_t i = buckets[hash % count];
    if (i < first)
        return NULL;
    for (;; i++) {
        uint32_t entry = chain[i - first];
        if ((entry | 1) == (hash | 1) && !strcmp(strings + symbols[i].st_name, name) &&
            symbols[i].st_shndx != SHN_UNDEF)
            return symbols + i;
        if (entry & 1)
            return NULL;
    }
}

void *driver_find(const char *name) {
    const Elf32_Sym *found = base ? own(name) : NULL;
    return found ? base + found->st_value : NULL;
}

// Which version of a function of the C library the driver was linked with.
static const char *version(uint32_t symbol) {
    Elf32_Half number = versions ? versions[symbol] & 0x7fff : 0;
    for (const Elf32_Verneed *file = needs; file && number > 1;) {
        const Elf32_Vernaux *entry = (const void *)((const uint8_t *)file + file->vn_aux);
        for (unsigned i = 0; i < file->vn_cnt; i++) {
            if (entry->vna_other == number)
                return strings + entry->vna_name;
            entry = (const void *)((const uint8_t *)entry + entry->vna_next);
        }
        file = file->vn_next ? (const void *)((const uint8_t *)file + file->vn_next) : NULL;
    }
    return NULL;
}

// While it starts, the driver opens itself again under the names of its file to see that all of its
// functions come from one library. They do, so these names lead back to it.
static void *again(const char *file, int how) {
    const char *name = file ? strrchr(file, '/') : NULL;
    name = name ? name + 1 : file;
    if (name && (!strncmp(name, "libGLES", 7) || !strncmp(name, "libEGL.", 7) ||
                 !strncmp(name, "libMali.", 8)))
        return base;
    return dlopen(file, how);
}
static void *look_up(void *library, const char *name) {
    return library == base ? driver_find(name) : dlsym(library, name);
}
static int let_go(void *library) { return library == base ? 0 : dlclose(library); }

// The driver maps the memory of its textures and surfaces with these two. Note which pieces there
// are. The kernel gives every other call to the driver as before.
static void *map_piece(void *wish, size_t bytes, int access, int flags, int file, long offset) {
    void *start = mmap(wish, bytes, access, flags, file, offset);
    if (start == MAP_FAILED || !(access & PROT_READ) || flags & MAP_ANONYMOUS)
        return start;
    pthread_mutex_lock(&pieces_lock);
    if (piece_count < MOST_PIECES)
        pieces[piece_count++] = (struct piece){start, bytes};
    pthread_mutex_unlock(&pieces_lock);
    return start;
}
static int unmap_piece(void *start, size_t bytes) {
    pthread_mutex_lock(&pieces_lock);
    for (unsigned i = 0; i < piece_count; i++)
        if (pieces[i].start == start) {
            pieces[i] = pieces[--piece_count];
            break;
        }
    int answer = munmap(start, bytes);
    pthread_mutex_unlock(&pieces_lock);
    return answer;
}
unsigned driver_memory(struct piece *out, unsigned most) {
    pthread_mutex_lock(&pieces_lock);
    unsigned count = piece_count;
    memcpy(out, pieces, (count < most ? count : most) * sizeof *out);
    pthread_mutex_unlock(&pieces_lock);
    return count;
}
bool driver_search(bool (*look)(const struct piece *, void *), void *argument) {
    bool found = false;
    pthread_mutex_lock(&pieces_lock);
    for (unsigned i = piece_count; i && !found; i--)
        found = look(pieces + i - 1, argument);
    pthread_mutex_unlock(&pieces_lock);
    return found;
}

static void *address(uint32_t number) {
    const Elf32_Sym *symbol = symbols + number;
    const char *name = strings + symbol->st_name;
    if (symbol->st_shndx != SHN_UNDEF)
        return base + symbol->st_value;
    void *place = NULL;
    // Only these belong to the window. Its other exports are for its own use.
    if (!strncmp(name, "DirectFB", 8) || !strcmp(name, "ioctl") || !strcmp(name, "__open_2"))
        return dlsym(window, name);
    if (!strcmp(name, "dlopen"))
        return again;
    if (!strcmp(name, "dlsym"))
        return look_up;
    if (!strcmp(name, "dlclose"))
        return let_go;
    if (!strcmp(name, "mmap"))
        return map_piece;
    if (!strcmp(name, "munmap"))
        return unmap_piece;
    const char *wanted = version(number);
    if (wanted)
        place = dlvsym(RTLD_DEFAULT, name, wanted);
    return place ? place : dlsym(RTLD_DEFAULT, name);
}

static const char *relocate(const Elf32_Rel *entry, uint32_t bytes) {
    for (const Elf32_Rel *end = entry + bytes / sizeof *entry; entry < end; entry++) {
        uint32_t *place = (uint32_t *)(base + entry->r_offset);
        uint32_t number = ELF32_R_SYM(entry->r_info), kind = ELF32_R_TYPE(entry->r_info);
        if (kind == R_ARM_RELATIVE) {
            *place += (uint32_t)base;
            continue;
        }
        if (kind != R_ARM_ABS32 && kind != R_ARM_GLOB_DAT && kind != R_ARM_JUMP_SLOT)
            return "The driver has a kind of address that is not known here.";
        uint32_t found = (uint32_t)address(number);
        if (!found && ELF32_ST_BIND(symbols[number].st_info) != STB_WEAK)
            return strings + symbols[number].st_name;
        *place = found + (kind == R_ARM_ABS32 ? *place : 0);
    }
    return NULL;
}

// An even entry is a place. An odd one says with 31 bits which of the next 31 words follow it.
static void relocate_packed(const uint32_t *entry, uint32_t bytes) {
    uint32_t *place = NULL;
    for (const uint32_t *end = entry + bytes / 4; entry < end; entry++) {
        if (!(*entry & 1)) {
            place = (uint32_t *)(base + *entry);
            *place++ += (uint32_t)base;
            continue;
        }
        for (uint32_t bits = *entry >> 1, i = 0; bits; bits >>= 1, i++)
            if (bits & 1)
                place[i] += (uint32_t)base;
        place += 31;
    }
}

static int access_of(const Elf32_Phdr *part) {
    return (part->p_flags & PF_R ? PROT_READ : 0) | (part->p_flags & PF_W ? PROT_WRITE : 0) |
           (part->p_flags & PF_X ? PROT_EXEC : 0);
}

static const char *map(int file, const Elf32_Phdr *parts, unsigned count) {
    uint32_t end = 0;
    for (unsigned i = 0; i < count; i++)
        if (parts[i].p_type == PT_LOAD && up(parts[i].p_vaddr + parts[i].p_memsz) > end)
            end = up(parts[i].p_vaddr + parts[i].p_memsz);
    if (!end)
        return "The driver has nothing to load.";
    uint8_t *place = mmap(NULL, end, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (place == MAP_FAILED)
        return "No room for the driver.";
    for (unsigned i = 0; i < count; i++) {
        const Elf32_Phdr *part = parts + i;
        if (part->p_type != PT_LOAD)
            continue;
        uint32_t from = down(part->p_vaddr), data = part->p_vaddr + part->p_filesz;
        if (mmap(place + from, data - from, access_of(part), MAP_PRIVATE | MAP_FIXED, file,
                 down(part->p_offset)) == MAP_FAILED)
            return "The driver cannot be mapped.";
        // The rest of the last page and the pages after it begin as zeros.
        uint32_t stop = part->p_vaddr + part->p_memsz;
        if (part->p_flags & PF_W)
            memset(place + data, 0, up(data) - data);
        if (up(stop) > up(data) &&
            mmap(place + up(data), up(stop) - up(data), access_of(part),
                 MAP_PRIVATE | MAP_FIXED | MAP_ANONYMOUS, -1, 0) == MAP_FAILED)
            return "No room for the driver's data.";
    }
    base = place;
    return NULL;
}

static const char *start(const Elf32_Phdr *parts, unsigned count) {
    const Elf32_Dyn *dynamic = NULL;
    for (unsigned i = 0; i < count; i++)
        if (parts[i].p_type == PT_DYNAMIC)
            dynamic = (const void *)(base + parts[i].p_vaddr);
    if (!dynamic)
        return "The driver is not a shared library.";
    uint32_t has[DT_RELR + 1] = {0};
    for (; dynamic->d_tag != DT_NULL; dynamic++) {
        void *place = base + dynamic->d_un.d_ptr;
        if (dynamic->d_tag >= 0 && dynamic->d_tag <= DT_RELR)
            has[dynamic->d_tag] = dynamic->d_un.d_val;
        else if (dynamic->d_tag == DT_GNU_HASH)
            hashes = place;
        else if (dynamic->d_tag == DT_VERSYM)
            versions = place;
        else if (dynamic->d_tag == DT_VERNEED)
            needs = place;
    }
    if (!hashes || !has[DT_SYMTAB] || !has[DT_STRTAB] || has[DT_TEXTREL])
        return "The driver has an unknown form.";
    symbols = (const void *)(base + has[DT_SYMTAB]);
    strings = (const void *)(base + has[DT_STRTAB]);
    if (has[DT_RELR])
        relocate_packed((const void *)(base + has[DT_RELR]), has[DT_RELRSZ]);
    const char *wrong = NULL;
    if (has[DT_REL])
        wrong = relocate((const void *)(base + has[DT_REL]), has[DT_RELSZ]);
    if (!wrong && has[DT_JMPREL])
        wrong = relocate((const void *)(base + has[DT_JMPREL]), has[DT_PLTRELSZ]);
    if (wrong)
        return wrong;
    for (unsigned i = 0; i < count; i++)
        if (parts[i].p_type == PT_GNU_RELRO)
            mprotect(base + down(parts[i].p_vaddr),
                     down(parts[i].p_vaddr + parts[i].p_memsz) - down(parts[i].p_vaddr), PROT_READ);
    if (has[DT_INIT])
        ((void (*)(void))(base + has[DT_INIT]))();
    void (**each)(void) = (void *)(base + has[DT_INIT_ARRAY]);
    for (uint32_t i = 0; i < has[DT_INIT_ARRAYSZ] / 4; i++)
        if (each[i])
            each[i]();
    return NULL;
}

const char *driver_open(const char *name) {
    // The driver's own list of libraries is only a wish here. libm is the one that a process may
    // not have yet.
    if (!dlopen("libm.so.6", RTLD_NOW | RTLD_GLOBAL))
        return "No library for mathematics.";
    window = dlopen("liblumo_window.so", RTLD_NOW | RTLD_LOCAL);
    if (!window)
        return "liblumo_window.so is missing.";
    int file = open(name, O_RDONLY | O_CLOEXEC);
    if (file < 0)
        return "The driver is missing.";
    Elf32_Ehdr head;
    Elf32_Phdr parts[MOST_SEGMENTS];
    const char *wrong = "The driver is not a library for this processor.";
    if (pread(file, &head, sizeof head, 0) == sizeof head &&
        !memcmp(head.e_ident, ELFMAG, SELFMAG) && head.e_ident[EI_CLASS] == ELFCLASS32 &&
        head.e_type == ET_DYN && head.e_machine == EM_ARM && head.e_phnum <= MOST_SEGMENTS &&
        head.e_phentsize == sizeof *parts &&
        pread(file, parts, head.e_phnum * sizeof *parts, head.e_phoff) ==
            (ssize_t)(head.e_phnum * sizeof *parts))
        wrong = map(file, parts, head.e_phnum);
    close(file);
    if (!wrong)
        wrong = start(parts, head.e_phnum);
    if (wrong)
        base = NULL;
    return wrong;
}
