#define RTLD_NEXT ((void *) -1)
extern void *dlsym(void *, const char *);
extern char *dlerror(void);

static long sys3(long n, long a, long b, long c) {
    register long r0 asm("r0") = a;
    register long r1 asm("r1") = b;
    register long r2 asm("r2") = c;
    register long r7 asm("r7") = n;
    asm volatile ("svc 0" : "=r"(r0) : "r"(r0), "r"(r1), "r"(r2), "r"(r7) : "memory");
    return r0;
}
static long my_write(int fd, const char *buf, long len) { return sys3(4, fd, (long)buf, len); }
static int my_strlen(const char *s) { int n=0; while (s && s[n]) n++; return n; }
static void pr(const char *s) { my_write(2, s, my_strlen(s)); }

static void *(*real_dlopen)(const char *, int) = 0;

void *dlopen(const char *name, int flags) {
    if (!real_dlopen) real_dlopen = (void *(*)(const char *, int))dlsym(RTLD_NEXT, "dlopen");
    pr("[interpose] dlopen(\""); pr(name ? name : "(null)"); pr("\")\n");
    void *r = real_dlopen(name, flags);
    if (r) {
        pr("[interpose]   -> OK\n");
    } else {
        char *e = dlerror();
        pr("[interpose]   -> FAILED: ");
        pr(e ? e : "(no dlerror)");
        pr("\n");
    }
    return r;
}
