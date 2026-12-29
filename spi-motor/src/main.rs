// Native, from-scratch reimplementation of the camera's pan/tilt motor
// control protocol, reverse-engineered from libdevice_kit.so (vendor
// binary). No miio_devicekit, no vendor library, no LAN protocol: this
// talks straight to the MS41909 motor driver chip over /dev/spidev0.0.
//
// Protocol (decoded from disassembly, cross-checked against spi_init,
// spi_read, spi_write, motor_h_dir_set, motor_h_dist_set, motor_h_stop):
//   - SPI: mode 3, 8 bits/word, 2,000,000 Hz, device /dev/spidev0.0
//   - Each byte sent/received over the wire is bit-reversed in software
//     (the chip shifts LSB-first; the controller here is MSB-first-only)
//   - Registers are 16-bit, addressed by a 7-bit address byte
//   - Read:  tx msg0 = [reverse(addr | 0x40)]   (1 byte, sets read flag)
//            rx msg1 = 2 bytes -> value = reverse(b0) | (reverse(b1)<<8)
//            CS stays asserted across both messages (two-message ioctl)
//   - Write: tx = [reverse(addr), reverse(val&0xff), reverse((val>>8)&0xff)]
//            single 3-byte message, half duplex
//   - Pan (horizontal) register = 0x29, tilt (vertical) register = 0x24
//   - Direction = bit 8 of the register (read-modify-write, clear+set)
//   - Start/run = clear bits then OR in 0x4FF on the low word (bits 0-7
//     and bit 10) -- the chip then free-runs on its own; there is NO
//     hardware step-count register
//   - Stop = clear those same run bits (AND with 0xFB00)
//
// This binary is deliberately conservative: it only ever runs for a
// caller-supplied duration in milliseconds, always sends an explicit
// stop afterward (even on error, via a best-effort cleanup), and a
// "read"-only mode exists to validate wiring with zero physical risk
// before any write is attempted.

use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::{thread, time::Duration};

// `VDFZ` in libdevice_kit.so, decoded with radare2: GPIO18 low, 1ms, high,
// 1ms, back low. NOT a one-time chip reset (that earlier guess was wrong) --
// `motor_h_start` and `motor_h_stop` each call this *every time*, right
// after their own spi_write to register 0x29/0x24, as a hardware
// latch/strobe: the MS41909 doesn't act on a register write until this
// pulse arrives. This is the actual missing piece that made the first
// calibration attempt move nothing -- our direction/start/stop writes were
// landing on the bus correctly the whole time, just never latched in.
fn vdfz_latch_pulse() -> std::io::Result<()> {
    let mut f = OpenOptions::new().write(true).open("/sys/class/gpio/gpio18/value")?;
    f.write_all(b"0")?;
    thread::sleep(Duration::from_millis(1));
    f.write_all(b"1")?;
    thread::sleep(Duration::from_millis(1));
    f.write_all(b"0")?;
    Ok(())
}

const SPI_IOC_WR_MODE32: i32 = 0x40046b05u32 as i32;
const SPI_IOC_WR_BITS_PER_WORD: i32 = 0x40016b03u32 as i32;
const SPI_IOC_WR_MAX_SPEED_HZ: i32 = 0x40046b04u32 as i32;
const SPI_IOC_MESSAGE_1: i32 = 0x40206b00u32 as i32;
const SPI_IOC_MESSAGE_2: i32 = 0x40406b00u32 as i32;

const REG_PAN: u8 = 0x29;
const REG_TILT: u8 = 0x24;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SpiIocTransfer {
    tx_buf: u64,
    rx_buf: u64,
    len: u32,
    speed_hz: u32,
    delay_usecs: u16,
    bits_per_word: u8,
    cs_change: u8,
    tx_nbits: u8,
    rx_nbits: u8,
    word_delay_usecs: u8,
    pad: u8,
}

fn reverse_byte(b: u8) -> u8 {
    let mut b = b;
    b = (b & 0xF0) >> 4 | (b & 0x0F) << 4;
    b = (b & 0xCC) >> 2 | (b & 0x33) << 2;
    b = (b & 0xAA) >> 1 | (b & 0x55) << 1;
    b
}

struct Spi {
    fd: std::fs::File,
}

impl Spi {
    fn open() -> std::io::Result<Self> {
        let fd = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/spidev0.0")?;
        let raw = fd.as_raw_fd();
        unsafe {
            let mode: u32 = 3;
            if libc::ioctl(raw, SPI_IOC_WR_MODE32, &mode as *const u32) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let bits: u8 = 8;
            if libc::ioctl(raw, SPI_IOC_WR_BITS_PER_WORD, &bits as *const u8) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let speed: u32 = 2_000_000;
            if libc::ioctl(raw, SPI_IOC_WR_MAX_SPEED_HZ, &speed as *const u32) < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(Spi { fd })
    }

    fn reg_read(&self, addr: u8) -> std::io::Result<u16> {
        let tx0 = [reverse_byte(addr | 0x40)];
        let rx1 = [0u8; 2];
        let mut xfers = [SpiIocTransfer::default(); 2];
        xfers[0].tx_buf = tx0.as_ptr() as u64;
        xfers[0].len = 1;
        xfers[1].rx_buf = rx1.as_ptr() as u64;
        xfers[1].len = 2;
        let raw = self.fd.as_raw_fd();
        unsafe {
            if libc::ioctl(raw, SPI_IOC_MESSAGE_2, xfers.as_ptr()) < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        let lo = reverse_byte(rx1[0]) as u16;
        let hi = reverse_byte(rx1[1]) as u16;
        Ok(lo | (hi << 8))
    }

    fn reg_write(&self, addr: u8, val: u16) -> std::io::Result<()> {
        let tx = [
            reverse_byte(addr),
            reverse_byte((val & 0xff) as u8),
            reverse_byte(((val >> 8) & 0xff) as u8),
        ];
        let mut xfer = SpiIocTransfer::default();
        xfer.tx_buf = tx.as_ptr() as u64;
        xfer.len = 3;
        let raw = self.fd.as_raw_fd();
        unsafe {
            if libc::ioctl(raw, SPI_IOC_MESSAGE_1, &xfer as *const SpiIocTransfer) < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

fn set_direction(spi: &Spi, reg: u8, dir_bit: bool) -> std::io::Result<()> {
    let mut v = spi.reg_read(reg)?;
    v &= !0x0100u16;
    if dir_bit {
        v |= 0x0100;
    }
    spi.reg_write(reg, v)?;
    thread::sleep(Duration::from_millis(3));
    Ok(())
}

// Matches `motor_h_start`/`motor_v_start` exactly: write, then latch pulse,
// then a short settle delay (motor_h_start uses usleep(0xbb8) = 3ms).
fn start_run(spi: &Spi, reg: u8) -> std::io::Result<()> {
    let v = spi.reg_read(reg)?;
    let v = (v & 0xfd00) | 0x4ff;
    spi.reg_write(reg, v)?;
    vdfz_latch_pulse()?;
    thread::sleep(Duration::from_millis(3));
    Ok(())
}

// Matches `motor_h_stop`/`motor_v_stop`: write, then latch pulse.
fn stop_run(spi: &Spi, reg: u8) -> std::io::Result<()> {
    let v = spi.reg_read(reg)?;
    let v = v & 0xfb00;
    spi.reg_write(reg, v)?;
    vdfz_latch_pulse()
}

// Decoded from `ms41909_param_init` in libdevice_kit.so: a sequence of raw
// register writes (current limit / microstep / channel config, addresses
// outside the pan=0x29/tilt=0x24 "operation" registers) with real delays
// between them, that `motor_init` runs once per chip reset. Never before
// replicated here -- the earlier "80ms pulse did move the camera" test
// relied on miio_devicekit's own already-live init from earlier in that
// boot; this makes the tool self-sufficient instead of assuming that.
fn ms41909_param_init(spi: &Spi) -> std::io::Result<()> {
    vdfz_latch_pulse()?;
    thread::sleep(Duration::from_millis(5));
    let seq: &[(u8, u16, u64)] = &[
        (0x0b, 0x80, 10),
        (0x20, 0xe03, 1),
        (0x22, 0x02, 1),
        (0x23, 0xd8d8, 1),
        (0x24, 0x900, 1),
        (0x25, 0xbff, 1),
        (0x27, 0x02, 1),
        (0x28, 0xd8d8, 1),
        (0x29, 0x900, 1),
        (0x2a, 0x1ff, 1),
    ];
    for &(addr, val, delay_ms) in seq {
        spi.reg_write(addr, val)?;
        thread::sleep(Duration::from_millis(delay_ms));
    }
    spi.reg_write(0x21, 0x87)?;
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!(
            "usage:\n  {} read\n  {} init\n  {} run <pan|tilt> <0|1 dir> <ms, max 500>",
            args[0], args[0], args[0]
        );
        std::process::exit(1);
    }

    let spi = match Spi::open() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to open/configure /dev/spidev0.0: {e}");
            std::process::exit(1);
        }
    };

    match args[1].as_str() {
        "rw_test" => {
            // Round-trip sanity check with a distinctive, unlikely-by-chance
            // value, to confirm basic SPI read/write fidelity before trusting
            // any other readback.
            for (name, reg) in [("pan", REG_PAN), ("tilt", REG_TILT)] {
                let before = spi.reg_read(reg);
                match spi.reg_write(reg, 0x1234) {
                    Ok(()) => {}
                    Err(e) => {
                        eprintln!("{name} write failed: {e}");
                        continue;
                    }
                }
                let after = spi.reg_read(reg);
                println!("{name}: before={before:?} wrote=0x1234 read_back={after:?}");
            }
        }
        "init" => {
            println!("running ms41909_param_init (GPIO18 reset pulse + register sequence)...");
            match ms41909_param_init(&spi) {
                Ok(()) => println!("init OK"),
                Err(e) => {
                    eprintln!("init failed: {e}");
                    std::process::exit(1);
                }
            }
            println!("after init: {:?}", spi.reg_read(REG_PAN));
            println!("after init: {:?}", spi.reg_read(REG_TILT));
        }
        "read" => {
            for (name, reg) in [("pan", REG_PAN), ("tilt", REG_TILT)] {
                match spi.reg_read(reg) {
                    Ok(v) => println!("{name} (reg 0x{reg:02x}) = 0x{v:04x}"),
                    Err(e) => println!("{name} (reg 0x{reg:02x}) read failed: {e}"),
                }
            }
        }
        "run" => {
            if args.len() < 5 {
                eprintln!("usage: {} run <pan|tilt> <0|1 dir> <ms, max 500>", args[0]);
                std::process::exit(1);
            }
            let reg = match args[2].as_str() {
                "pan" => REG_PAN,
                "tilt" => REG_TILT,
                _ => {
                    eprintln!("axis must be pan or tilt");
                    std::process::exit(1);
                }
            };
            let dir: bool = args[3] == "1";
            let ms: u64 = args[4].parse().unwrap_or(0);
            let ms = ms.min(500); // hard safety cap: never run more than half a second unattended

            println!("before: {:?}", spi.reg_read(reg));
            if let Err(e) = set_direction(&spi, reg, dir) {
                eprintln!("set_direction failed: {e}");
                std::process::exit(1);
            }
            if let Err(e) = start_run(&spi, reg) {
                eprintln!("start_run failed: {e}, attempting stop anyway");
                let _ = stop_run(&spi, reg);
                std::process::exit(1);
            }
            thread::sleep(Duration::from_millis(ms));
            let stop_result = stop_run(&spi, reg);
            println!("after: {:?}, stop_result: {:?}", spi.reg_read(reg), stop_result);
        }
        _ => {
            eprintln!("unknown command: {}", args[1]);
            std::process::exit(1);
        }
    }
}
