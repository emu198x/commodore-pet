# commodore-pet

The Commodore PET family: shared PET wiring, the 2001, 4032 and 8032 boards, and the headless runtime.

| Crate | Registry |
|---|---|
| [`emu198x-common-commodore-pet`](crates/emu198x-common-commodore-pet) | [crates.io](https://crates.io/crates/emu198x-common-commodore-pet) |
| [`emu198x-machine-commodore-pet-2001-320008`](crates/emu198x-machine-commodore-pet-2001-320008) | [crates.io](https://crates.io/crates/emu198x-machine-commodore-pet-2001-320008) |
| [`emu198x-machine-commodore-pet-2001n-32k`](crates/emu198x-machine-commodore-pet-2001n-32k) | [crates.io](https://crates.io/crates/emu198x-machine-commodore-pet-2001n-32k) |
| [`emu198x-machine-commodore-pet-4032`](crates/emu198x-machine-commodore-pet-4032) | [crates.io](https://crates.io/crates/emu198x-machine-commodore-pet-4032) |
| [`emu198x-machine-commodore-pet-8032`](crates/emu198x-machine-commodore-pet-8032) | [crates.io](https://crates.io/crates/emu198x-machine-commodore-pet-8032) |
| [`emu198x-runtime-commodore-pet`](crates/emu198x-runtime-commodore-pet) | [crates.io](https://crates.io/crates/emu198x-runtime-commodore-pet) |

Part of [Emu198x](https://github.com/emu198x/emu198x), a family of
cycle-accurate retro-computing emulators. Used by the Emu198x Commodore PET binary and the browser fleet.

The runtime recognises the ROMs in MAME's PET sets by checksum, so it finds them
in the ROM directory as zips or loose files under any name.

Each crate is versioned on its own and bumps only when it changes. Releases go
through release-plz: merging its release pull request tags the crate and
publishes it.

Licensed GPL-2.0-or-later.
