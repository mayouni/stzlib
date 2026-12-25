/* THE FENCE ALLOCATOR of the media fuzz harness (src/fuzz_media.zig; RADAR-USB2SHELL-01 (a)).
 *
 * The UB sanitizer sees a bad shift or a bad index into an array it knows; it does not see a read past the end of a
 * heap buffer, which is what a length taken from the file produces. So the vendored C is compiled with malloc, calloc,
 * realloc and free renamed to these: each block ends at the edge of a page nobody may touch, and the first byte read
 * or written past it stops the program at that instruction. What falls in the few bytes that alignment leaves before
 * the edge is caught for writes, by a pattern checked when the block is freed.
 *
 * A block over STZ_FENCE_MAX answers NULL: the out-of-memory path is exercised too, and a declared size of two
 * billion does not reach this machine's page file. */
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#define PAGE 4096u
#define FILL 0xA5
#define STZ_FENCE_MAX (48u * 1024u * 1024u)

size_t stz_fence_live = 0;
size_t stz_fence_total = 0;
size_t stz_fence_refused = 0;

typedef struct { void *base; size_t size; uint32_t magic; uint32_t pad; } Head; /* on the block's first page */

static size_t span(size_t n) { return (n + 8 + PAGE - 1) / PAGE * PAGE; }

void *stz_fence_malloc(size_t n) {
    if (n > STZ_FENCE_MAX) { stz_fence_refused++; return NULL; }
    size_t body = span(n);
    unsigned char *base = (unsigned char *)VirtualAlloc(NULL, PAGE + body + PAGE, MEM_RESERVE, PAGE_NOACCESS);
    if (!base) return NULL;
    if (!VirtualAlloc(base, PAGE + body, MEM_COMMIT, PAGE_READWRITE)) { VirtualFree(base, 0, MEM_RELEASE); return NULL; }
    unsigned char *end = base + PAGE + body;
    /* 16 bytes or more may be a struct with bytes after it, whatever its size: never under 8 */
    size_t align = (n % 16 == 0) ? 16 : (n >= 16 || n % 8 == 0) ? 8 : (n % 4 == 0) ? 4 : 1;
    unsigned char *p = (unsigned char *)((uintptr_t)(end - n) & ~(uintptr_t)(align - 1));
    memset(base + PAGE, FILL, (size_t)(p - (base + PAGE)));
    memset(p, 0xCD, n); /* what an uninitialised read would see */
    memset(p + n, FILL, (size_t)(end - (p + n)));
    Head *h = (Head *)base;
    h->base = p; h->size = n; h->magic = 0x57A21E;
    stz_fence_live++; stz_fence_total++;
    return p;
}

static Head *head_of(void *p) {
    MEMORY_BASIC_INFORMATION mi;
    if (!VirtualQuery(p, &mi, sizeof mi)) __builtin_trap();
    Head *h = (Head *)mi.AllocationBase;
    if (h->magic != 0x57A21E || h->base != p) __builtin_trap(); /* a pointer that is no block of ours */
    return h;
}

void stz_fence_free(void *p) {
    if (!p) return;
    Head *h = head_of(p);
    unsigned char *base = (unsigned char *)h, *q = (unsigned char *)p, *end = base + PAGE + span(h->size);
    for (unsigned char *t = q + h->size; t < end; t++) if (*t != FILL) __builtin_trap(); /* written past the end */
    for (unsigned char *t = base + PAGE; t < q; t++) if (*t != FILL) __builtin_trap();   /* written before the start */
    stz_fence_live--;
    VirtualFree(base, 0, MEM_RELEASE);
}

void *stz_fence_calloc(size_t a, size_t b) {
    if (b && a > STZ_FENCE_MAX / b) { stz_fence_refused++; return NULL; }
    void *p = stz_fence_malloc(a * b);
    if (p) memset(p, 0, a * b);
    return p;
}

void *stz_fence_realloc(void *p, size_t n) {
    if (!p) return stz_fence_malloc(n);
    if (!n) { stz_fence_free(p); return NULL; }
    size_t old = head_of(p)->size;
    void *q = stz_fence_malloc(n);
    if (!q) return NULL;
    memcpy(q, p, old < n ? old : n);
    stz_fence_free(p);
    return q;
}
