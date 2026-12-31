# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.53.6](https://github.com/emu198x/commodore-pet/compare/emu198x-common-commodore-pet-v0.53.5...emu198x-common-commodore-pet-v0.53.6) - 2026-12-31

### Added

- load and save programs with the PET's cassette

## [0.53.5](https://github.com/emu198x/commodore-pet/compare/emu198x-common-commodore-pet-v0.53.4...emu198x-common-commodore-pet-v0.53.5) - 2026-12-30

### Performance

- run the PET with about half the processor time

## [0.53.4](https://github.com/emu198x/commodore-pet/compare/emu198x-common-commodore-pet-v0.53.3...emu198x-common-commodore-pet-v0.53.4) - 2026-12-22

### Fixed

- show the project's homepage on crates.io

### Changed

- First release under the `emu198x-common-commodore-pet` name. Until now the crate was
  `common-commodore-pet`, versioned with the Emu198x suite and unpublished.

## [0.2.0](https://github.com/emu198x/emu198x/releases/tag/machine-commodore-pet-v0.2.0) - 2026-06-04

### Added

- 6502 group on the shared debug tools (8 machines + Atari 800XL)
- *(pet)* add 32 × 24 px CRTC border to inline renderer
- extract Commodore PET from donor codebase

### Fixed

- Commodore PET boots to BASIC READY
- *(6502)* move items before the test module (clippy items_after_test_module)

### Other

- *(release)* independent per-machine versioning, baseline 0.2.0
- rustfmt the workspace clean
- workspace clippy autofix sweep
