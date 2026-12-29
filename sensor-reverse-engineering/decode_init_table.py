#!/usr/bin/env python3
"""Decode the SC2235 sensor init register table out of
libdrv_ms_cus_sc2235.so (pulled from /lib on the camera). Each entry is
4 bytes: {u16 reg_addr, s16 value_or_delay_ms}. A reg_addr of 0xFFFF marks
a delay entry instead of a register write (value field is milliseconds).
The table ends after 488 bytes (119 entries), the last being the
standard SmartSens streaming-enable write: reg 0x0100 = 0x01.

Validated via Sensor_id_table, which stores the expected chip-ID
readback at registers 0x3107/0x3108 -- 0x22 and 0x35, i.e. the sensor's
own model number, "2235", confirming the field order/byte order here is
correct.
"""
import struct
import sys

SO_PATH = sys.argv[1] if len(sys.argv) > 1 else "libdrv_ms_cus_sc2235.so"
DATA_VADDR_TO_FILE_OFFSET_DELTA = 0x8000  # this build's .data load bias

TABLES = {
    "Sensor_init_table": (0xa2d8, 488),
    "expo_reg": (0xa2b8, 12),
    "gain_reg": (0xa2c4, 12),
    "vts_reg": (0xa2b0, 8),
    "mirror_reg": (0xa2d0, 8),
    "nr_reg": (0xa2a8, 8),
    "nr2_reg": (0xa2a0, 8),
    "nr3_reg": (0xa29c, 4),
    "DPC_reg": (0xa294, 8),
    "Sensor_id_table": (0xa4c0, 8),
}


def decode(data: bytes, vaddr: int, size: int):
    off = vaddr - DATA_VADDR_TO_FILE_OFFSET_DELTA
    body = data[off:off + size]
    entries = []
    for i in range(0, len(body) - 3, 4):
        reg, val = struct.unpack_from("<Hh", body, i)
        if reg == 0xFFFF:
            entries.append(("delay_ms", val))
        else:
            entries.append((f"0x{reg:04x}", val & 0xFF))
    return entries


def main():
    data = open(SO_PATH, "rb").read()
    for name, (vaddr, size) in TABLES.items():
        print(f"\n=== {name} ===")
        for reg, val in decode(data, vaddr, size):
            print(f"  {reg} = 0x{val:02x}" if reg != "delay_ms" else f"  delay {val}ms")


if __name__ == "__main__":
    main()
