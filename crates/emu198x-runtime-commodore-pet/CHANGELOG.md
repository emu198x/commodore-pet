# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.54.4](https://github.com/emu198x/commodore-pet/compare/emu198x-runtime-commodore-pet-v0.54.3...emu198x-runtime-commodore-pet-v0.54.4) - 2027-01-02

### Fixed

- type lines into a large program without losing characters

## [0.54.3](https://github.com/emu198x/commodore-pet/compare/emu198x-runtime-commodore-pet-v0.54.2...emu198x-runtime-commodore-pet-v0.54.3) - 2026-12-31

### Added

- load and save programs with the PET's cassette

## [0.54.2](https://github.com/emu198x/commodore-pet/compare/emu198x-runtime-commodore-pet-v0.54.1...emu198x-runtime-commodore-pet-v0.54.2) - 2026-12-30

### Performance

- convert the PET's finished picture in one go

## [0.54.1](https://github.com/emu198x/commodore-pet/compare/emu198x-runtime-commodore-pet-v0.54.0...emu198x-runtime-commodore-pet-v0.54.1) - 2026-12-22

### Fixed

- show the project's homepage on crates.io

## [0.54.0](https://github.com/emu198x/commodore-pet/compare/emu198x-runtime-commodore-pet-v0.53.3...emu198x-runtime-commodore-pet-v0.54.0) - 2026-12-22

### Added

- [**breaking**] recognise ROMs by checksum and move to shell 0.45

### Changed

- First release under the `emu198x-runtime-commodore-pet` name. Until now the crate was
  `runtime-commodore-pet`, versioned with the Emu198x suite and unpublished.

## [0.2.0](https://github.com/emu198x/emu198x/releases/tag/runtime-commodore-pet-v0.2.0) - 2026-06-04

### Added

- 6502 group on the shared debug tools (8 machines + Atari 800XL)
- *(pet)* operational parity — runtime crate, MCP server, shell-backed script

### Other

- *(release)* independent per-machine versioning, baseline 0.2.0
- rustfmt the workspace clean
- workspace clippy autofix sweep
