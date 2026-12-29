extern int MI_SYS_Init(void);

static long my_write(int fd, const char *buf, long len) {
    long ret;
    register long r0 asm("r0") = fd;
    register long r1 asm("r1") = (long)buf;
    register long r2 asm("r2") = len;
    register long r7 asm("r7") = 4; // __NR_write on ARM EABI
    asm volatile ("svc 0" : "=r"(r0) : "r"(r0), "r"(r1), "r"(r2), "r"(r7) : "memory");
    ret = r0;
    return ret;
}

static void my_exit(int code) {
    register long r0 asm("r0") = code;
    register long r7 asm("r7") = 248; // __NR_exit_group -- NOT __NR_exit (1):
    // MI_SYS_Init() can spawn background worker threads (observed once it got
    // past the libOMX_BELA.so/libm issue below); __NR_exit only kills the
    // calling thread and leaves those running, which starved the whole
    // system hard enough that even SSH's handshake stopped completing,
    // with no remote recovery path. Always use exit_group here, and run
    // any test of this binary under a shell-side `timeout N ...` too.
    asm volatile ("svc 0" :: "r"(r0), "r"(r7));
    __builtin_unreachable();
}

void _start(void) {
    my_write(1, "hello, no glibc startup here\n", 30);
    int r = MI_SYS_Init();
    my_write(1, "called MI_SYS_Init\n", 20);
    my_exit(r);
}
