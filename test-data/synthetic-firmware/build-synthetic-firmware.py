#!/usr/bin/env python3
"""Build synthetic, fully-free firmware images that prove a machine boots.

Most machines here need their manufacturer's ROM to reach a prompt, and that
ROM cannot be copied to a public CI runner. So the claim that matters most —
"does this machine start at all" — is the one public CI can least often
check.

A synthetic firmware image answers a weaker but real version of it. Every
machine crate takes its ROM as bytes, so the ROM socket can hold code this
project wrote. That proves the reset vector is fetched, the ROM is readable
where the memory map says it is, the CPU executes, the video chip takes its
programming, and a frame reaches the framebuffer.

**It does not prove the manufacturer's firmware boots.** That is a different
and stronger claim, available only where the real ROM may be distributed —
the Sinclair and Amstrad line, which boots its own firmware in CI. The two
should be worded differently wherever they are reported.

## The Commodore PET images

A KERNAL that fills screen RAM, a character ROM that makes the fill visible
only if it ran, a control KERNAL that spins immediately, and zero-filled BASIC
and editor ROMs. The 4 KiB character ROM and the BASIC 4 ROM are the
variants the browser and runtime firmware contract uses.

`--check` rebuilds the images and compares them with the committed files
instead of writing, for CI.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

HERE = Path(__file__).parent

def _6502_rom(program: bytes, size: int, base: int) -> bytes:
    """A 6502 ROM with its reset vector pointed at the first byte."""
    rom = bytearray(b"\xFF" * size)
    rom[:len(program)] = program
    vector = size - 4
    rom[vector] = base & 0xFF
    rom[vector + 1] = base >> 8
    return bytes(rom)

def commodore_pet_kernal() -> bytes:
    """Commodore PET, 4 KiB KERNAL at `$F000`.

    The PET is monochrome, so there is no colour to flood. The signal is
    character output instead: the character ROM beside this one defines
    glyph 0 as blank and glyph 1 as solid, and this fills screen RAM at
    `$8000` with glyph 1.

    That split is the load-bearing part. A character ROM whose *every* glyph
    was solid would light the screen without the CPU doing anything, and the
    test would pass on a machine that never executed an instruction. Power-on
    screen RAM holds glyph 0, which is blank, so the display can only light
    if the fill ran.
    """
    code = bytes([
        0x78,                    # sei
        0xA9, 0x01,              # lda #$01     glyph 1
        0xA2, 0x00,              # ldx #$00
        0x9D, 0x00, 0x80,        # loop: sta $8000,x
        0x9D, 0x00, 0x81,        #       sta $8100,x
        0x9D, 0x00, 0x82,        #       sta $8200,x
        0x9D, 0x00, 0x83,        #       sta $8300,x
        0xE8,                    #       inx
        0xD0, 0xF1,              #       bne loop
        0x4C, 0x14, 0xF0,        # jmp $F014
    ])
    return _6502_rom(code, 0x1000, 0xF000)


def commodore_pet_kernal_control() -> bytes:
    return _6502_rom(bytes([0x78, 0x4C, 0x01, 0xF0]), 0x1000, 0xF000)


def commodore_pet_chargen() -> bytes:
    """Glyph 0 blank, glyph 1 solid, the rest blank. The blank glyph 0 is
    what stops the screen lighting without the CPU."""
    rom = bytearray(0x800)
    rom[8:16] = b"\xFF" * 8
    rom[0x408:0x410] = b"\xFF" * 8  # CA2 selects either 1 KiB bank.
    return bytes(rom)


def zero_rom(size: int) -> bytes:
    return b"\x00" * size


# name -> builder.
IMAGES = {
    "commodore-pet-kernal.rom": commodore_pet_kernal,
    "commodore-pet-kernal-control.rom": commodore_pet_kernal_control,
    "commodore-pet-chargen.rom": commodore_pet_chargen,
    # Browser/runtime firmware contract includes both 2 KiB character banks.
    "commodore-pet-chargen-4k.rom": lambda: commodore_pet_chargen() * 2,
    "commodore-pet-basic.rom": lambda: zero_rom(0x2000),
    "commodore-pet-basic-4.rom": lambda: zero_rom(0x3000),
    "commodore-pet-editor.rom": lambda: zero_rom(0x800),
}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out-dir", type=Path, default=HERE)
    parser.add_argument(
        "--check",
        action="store_true",
        help="rebuild and compare with the committed images instead of writing",
    )
    args = parser.parse_args()

    drifted = []
    for name, builder in sorted(IMAGES.items()):
        path = args.out_dir / name
        image = builder()
        if args.check:
            current = path.read_bytes() if path.exists() else b""
            if current != image:
                drifted.append(name)
        else:
            path.write_bytes(image)
            print(f"wrote {path} ({len(image)} bytes)")

    if drifted:
        print(f"synthetic firmware images have drifted: {', '.join(drifted)}", file=sys.stderr)
        print(
            "Run `python3 test-data/synthetic-firmware/build-synthetic-firmware.py` and commit.",
            file=sys.stderr,
        )
        return 1
    if args.check:
        print(f"synthetic firmware images are current ({len(IMAGES)})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
