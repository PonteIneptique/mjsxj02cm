#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use core::ffi::c_void;

#[inline(always)]
unsafe fn sys_write(fd: i32, buf: *const u8, len: usize) -> isize {
    let ret: isize;
    asm!(
        "svc 0",
        inlateout("r0") fd as isize => ret,
        in("r1") buf,
        in("r2") len,
        in("r7") 4,
        lateout("r2") _, lateout("r1") _,
        options(nostack)
    );
    ret
}

#[inline(always)]
unsafe fn sys_exit_group(code: i32) -> ! {
    asm!(
        "svc 0",
        in("r0") code,
        in("r7") 248,
        options(noreturn, nostack)
    );
}

#[repr(C)]
struct KernelSigaction {
    handler: usize,
    flags: usize,
    restorer: usize,
    mask: [u32; 2],
}

// Ignore SIGPIPE: the rtspserver-side pipe only has an active reader while
// an RTSP client is connected, so writing with nobody watching must fail
// cheaply (EPIPE) instead of killing this process (the default SIGPIPE
// action), the way the real framegrabber's own write-retry loop survives it.
#[inline(always)]
unsafe fn sys_ignore_sigpipe() {
    const SIG_IGN: usize = 1;
    const SIGPIPE: i32 = 13;
    let act = KernelSigaction { handler: SIG_IGN, flags: 0, restorer: 0, mask: [0, 0] };
    asm!(
        "svc 0",
        in("r0") SIGPIPE,
        in("r1") &act,
        in("r2") 0,
        in("r3") 8usize,
        in("r7") 174, // __NR_rt_sigaction
        lateout("r0") _,
        options(nostack)
    );
}

#[inline(always)]
unsafe fn sys_open(path: *const u8, flags: i32, mode: i32) -> i32 {
    let ret: i32;
    asm!(
        "svc 0",
        inlateout("r0") path as i32 => ret,
        in("r1") flags,
        in("r2") mode,
        in("r7") 5, // __NR_open
        options(nostack)
    );
    ret
}

#[inline(always)]
unsafe fn sys_write_fd(fd: i32, buf: *const u8, len: usize) -> isize {
    sys_write(fd, buf, len)
}

// Blocking pipe writes can return short (partial) writes; loop until the
// whole payload is out, same as the real framegrabber's write-retry loop.
unsafe fn write_all(fd: i32, mut buf: *const u8, mut len: usize) -> bool {
    while len > 0 {
        let n = sys_write_fd(fd, buf, len);
        if n <= 0 {
            return false;
        }
        buf = buf.add(n as usize);
        len -= n as usize;
    }
    true
}

fn print(s: &str) {
    unsafe {
        sys_write(1, s.as_ptr(), s.len());
    }
}

fn print_i32(v: i32) {
    let mut buf = [0u8; 11];
    let mut i = 11;
    let neg = v < 0;
    let mut uv: u32 = if neg { (-(v as i64)) as u32 } else { v as u32 };
    if uv == 0 {
        print("0");
        return;
    }
    while uv > 0 {
        i -= 1;
        buf[i] = b'0' + (uv % 10) as u8;
        uv /= 10;
    }
    if neg {
        i -= 1;
        buf[i] = b'-';
    }
    unsafe {
        sys_write(1, buf.as_ptr().add(i), 11 - i);
    }
}

fn print_u32_hex(mut v: u32) {
    let mut buf = [0u8; 8];
    for i in (0..8).rev() {
        let nib = (v & 0xF) as u8;
        buf[i] = if nib < 10 { b'0' + nib } else { b'a' + nib - 10 };
        v >>= 4;
    }
    unsafe {
        sys_write(1, buf.as_ptr(), 8);
    }
}

extern "C" {
    fn shbf_rcv_global_init() -> i32;
    fn shbf_rcv_global_exit();
    fn shbf_get_size(buf: *mut u8) -> i32;
    fn shbf_free(buf: *mut u8);

    fn ev_default_loop(flags: u32) -> *mut c_void;
    fn ev_run(loop_: *mut c_void, flags: i32) -> i32;

    fn shbfev_rcv_create(loop_: *mut c_void, path: *const u8, a2: i32, a3: *mut c_void) -> *mut u8;
    fn shbfev_rcv_event(
        handle: *mut u8,
        kind: i32,
        cb: unsafe extern "C" fn(*mut u8, *mut u8) -> i32,
        ctx: *mut i32,
    ) -> i32;
    fn shbfev_rcv_start(handle: *mut u8) -> i32;
}

static mut CHANNEL_ID: i32 = 0;
static mut OUT_FD: i32 = -1;
static mut FRAME_COUNT: i32 = 0;

unsafe extern "C" fn on_video_frame(_ctx: *mut u8, buf: *mut u8) -> i32 {
    if buf.is_null() {
        return -1;
    }
    let size = shbf_get_size(buf);
    FRAME_COUNT += 1;
    if size > 0x20 {
        let payload = buf.add(0x20);
        let payload_len = (size - 0x20) as usize;
        if OUT_FD >= 0 {
            write_all(OUT_FD, payload, payload_len);
        }
        if FRAME_COUNT <= 10 || FRAME_COUNT % 200 == 0 {
            print("frame #");
            print_i32(FRAME_COUNT);
            print(" size=");
            print_i32(size);
            print("\n");
        }
    }
    shbf_free(buf);
    0
}

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    print("rust-framegrabber: feeding rtspserver's pipe\n");

    sys_ignore_sigpipe();

    if shbf_rcv_global_init() != 0 {
        print("shbf_rcv_global_init FAILED\n");
        sys_exit_group(1);
    }
    print("shbf_rcv_global_init OK\n");

    // The real rtspserver (already running, unmodified) reads frames from
    // this named pipe; it already has it open for reading, so our O_WRONLY
    // open below succeeds immediately instead of blocking for a reader.
    let pipe_path = b"/mnt/data/etc/framegrabber/rtsp_mainstream\0";
    OUT_FD = sys_open(pipe_path.as_ptr(), 1, 0); // O_WRONLY, no O_CREAT: it's a FIFO
    print("pipe fd = ");
    print_i32(OUT_FD);
    print("\n");
    if OUT_FD < 0 {
        sys_exit_group(1);
    }

    let loop_ = ev_default_loop(0);
    if loop_.is_null() {
        print("ev_default_loop FAILED\n");
        sys_exit_group(1);
    }
    print("ev_default_loop OK, loop=0x");
    print_u32_hex(loop_ as u32);
    print("\n");

    // Matches the real deployment's existing choice (framegrabber was run
    // with "-c 1" = substream, 640x384) so bandwidth/latency stay the same.
    let path = b"/run/video_substream\0";
    let handle = shbfev_rcv_create(loop_, path.as_ptr(), 1, core::ptr::null_mut());
    if handle.is_null() {
        print("shbfev_rcv_create FAILED\n");
        sys_exit_group(1);
    }
    print("shbfev_rcv_create OK, handle=0x");
    print_u32_hex(handle as u32);
    print("\n");

    CHANNEL_ID = 0;
    let r = shbfev_rcv_event(handle, 2, on_video_frame, &mut CHANNEL_ID as *mut i32);
    print("shbfev_rcv_event(type=2) returned ");
    print_i32(r);
    print("\n");

    let r = shbfev_rcv_start(handle);
    print("shbfev_rcv_start returned ");
    print_i32(r);
    print("\n");

    if r < 0 {
        shbf_rcv_global_exit();
        sys_exit_group(1);
    }

    print("entering ev_run...\n");
    ev_run(loop_, 0);
    print("ev_run returned (should not normally happen)\n");

    shbf_rcv_global_exit();
    sys_exit_group(0);
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    unsafe {
        print("PANIC\n");
        sys_exit_group(101);
    }
}
