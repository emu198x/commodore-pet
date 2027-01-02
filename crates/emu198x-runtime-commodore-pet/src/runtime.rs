//! Runtime wrapper for the Commodore PET.

use crate::machine::Pet;
use emu198x_shell::{
    AudioPacket, CapabilitySet, ControlCommand, FirmwareSet, FramePacket, HostIo, MachineCore,
    MachineError, MachineProfile, MachineTime, MediaImage, MediaKind, MediaSet,
    MediaTransportAction, PixelFormat, ResetKind, RunResult, StopReason,
};

use crate::input::apply_input_event;
use crate::profiles::{
    BASIC_FIRMWARE_ID, CHAR_FIRMWARE_ID, EDITOR_FIRMWARE_ID, KERNAL_FIRMWARE_ID, Model, profile_for,
};
use crate::snapshot;
use emu198x_commodore_datasette::Datasette;
use emu198x_shell::display::Display;

const KERNAL_SIZE: usize = 4 * 1024;
const EDITOR_SIZE: usize = 2 * 1024;
const CHAR_SIZE: usize = 2 * 1024;
const AUDIO_SAMPLE_RATE: u32 = 48_000;

/// Frames of boot before a queued PRG is injected. The KERNAL reaches a usable
/// editor well inside this; the machine crate's keyboard tests use the same
/// 120-frame budget before typing.
const PRG_AUTOLOAD_FRAME: u64 = 120;

// BASIC's zero-page pointers on the Rev 3 (BASIC 2.0/4.0) ROMs this runtime
// models. They are *not* the C64/VIC-20 addresses — those sit two bytes further
// on — and the keyboard buffer moved too: $0277 is the C64's buffer but the
// ninth byte of the PET's.
//
// Source: Commodore, *PET/CBM Personal Computer Guide* (1980), Table 6-2 "PET
// Memory Map (Rev. 3 ROMs)".
/// Start of BASIC text; the user program area begins at $0401.
const BASIC_TXTTAB: u16 = 0x0028;
/// Start of variables, end of variables, end of arrays — all set just past a
/// loaded program so RUN and variable allocation agree about where it ends.
const BASIC_VARTAB: u16 = 0x002A;
const BASIC_ARYTAB: u16 = 0x002C;
const BASIC_STREND: u16 = 0x002E;
/// Keyboard buffer (10 bytes) and the count of characters in it.
const KEYBOARD_BUFFER: u16 = 0x026F;
const KEYBOARD_COUNT: u16 = 0x009E;
/// The buffer holds ten characters; a longer launch command would wrap.
const KEYBOARD_BUFFER_LEN: usize = 10;

/// This machine's keyboard for the shared `press_key` / `type_string` tools:
/// the standard layout, backed by this machine's own key-name resolver so a
/// character it cannot type is refused rather than silently dropped (#1196).
static KEYBOARD: emu198x_shell::StandardKeyboard = emu198x_shell::StandardKeyboard::new(
    emu198x_shell::STANDARD_KEY_TIMING,
    crate::input::knows_key_name,
)
.with_catch_up(catch_up_frames);

/// How long after `ch` the ROM can take another key. Keys typed while BASIC
/// stores a line wait in a ten-key buffer, and are lost once it is full.
///
/// With 27 KB of program, storing a 74-character expression needs up to 45
/// frames more than the buffer covers, and a short line up to 5. Replacing a
/// line moves the program twice, which the figure allows for.
fn catch_up_frames(ch: char, line_length: u32) -> u32 {
    if matches!(ch, '\n' | '\r') {
        60 + line_length / 2
    } else {
        0
    }
}

pub struct PetRuntime {
    profile: MachineProfile,
    model: Model,
    machine: Option<Pet>,
    time: MachineTime,
    rgba_framebuffer: Vec<u8>,
    rgba_width: u32,
    rgba_height: u32,
    /// PRG image waiting for the machine to finish booting.
    pending_prg: Option<Vec<u8>>,
}

impl PetRuntime {
    #[must_use]
    pub fn blank(model: Model) -> Self {
        Self {
            profile: profile_for(model),
            model,
            machine: None,
            time: MachineTime::default(),
            rgba_framebuffer: Vec::new(),
            rgba_width: 0,
            rgba_height: 0,
            pending_prg: None,
        }
    }

    /// Build from explicit ROMs.
    ///
    /// # Errors
    ///
    /// Returns `MachineError::InvalidFirmware` if any size is wrong.
    pub fn new(
        model: Model,
        kernal: Vec<u8>,
        basic: Vec<u8>,
        editor: Vec<u8>,
        char_rom: Vec<u8>,
    ) -> Result<Self, MachineError> {
        let mut runtime = Self::blank(model);
        runtime.set_roms(kernal, basic, editor, char_rom)?;
        Ok(runtime)
    }

    /// Build from a profile firmware set.
    ///
    /// # Errors
    ///
    /// Returns an error if firmware validation fails.
    pub fn from_firmware(model: Model, firmware: &FirmwareSet<'_>) -> Result<Self, MachineError> {
        let profile = profile_for(model);
        firmware.validate_for_profile(&profile)?;
        let kernal =
            firmware
                .bytes(KERNAL_FIRMWARE_ID)
                .ok_or_else(|| MachineError::MissingFirmware {
                    id: KERNAL_FIRMWARE_ID.to_owned(),
                })?;
        let basic =
            firmware
                .bytes(BASIC_FIRMWARE_ID)
                .ok_or_else(|| MachineError::MissingFirmware {
                    id: BASIC_FIRMWARE_ID.to_owned(),
                })?;
        let editor =
            firmware
                .bytes(EDITOR_FIRMWARE_ID)
                .ok_or_else(|| MachineError::MissingFirmware {
                    id: EDITOR_FIRMWARE_ID.to_owned(),
                })?;
        let char_rom =
            firmware
                .bytes(CHAR_FIRMWARE_ID)
                .ok_or_else(|| MachineError::MissingFirmware {
                    id: CHAR_FIRMWARE_ID.to_owned(),
                })?;
        Self::new(
            model,
            kernal.to_vec(),
            basic.to_vec(),
            editor.to_vec(),
            char_rom.to_vec(),
        )
    }

    /// Replace ROMs and rebuild.
    ///
    /// # Errors
    ///
    /// Returns `MachineError::InvalidFirmware` if any size is wrong.
    pub fn set_roms(
        &mut self,
        kernal: Vec<u8>,
        basic: Vec<u8>,
        editor: Vec<u8>,
        char_rom: Vec<u8>,
    ) -> Result<(), MachineError> {
        if kernal.len() != KERNAL_SIZE {
            return Err(MachineError::InvalidFirmware {
                id: KERNAL_FIRMWARE_ID.to_owned(),
                reason: format!("KERNAL is {} bytes; expected {KERNAL_SIZE}", kernal.len()),
            });
        }
        let basic_size = self.model.basic_size();
        if basic.len() != basic_size {
            return Err(MachineError::InvalidFirmware {
                id: BASIC_FIRMWARE_ID.to_owned(),
                reason: format!("BASIC is {} bytes; expected {basic_size}", basic.len()),
            });
        }
        if editor.len() != EDITOR_SIZE {
            return Err(MachineError::InvalidFirmware {
                id: EDITOR_FIRMWARE_ID.to_owned(),
                reason: format!("editor is {} bytes; expected {EDITOR_SIZE}", editor.len()),
            });
        }
        if char_rom.len() != CHAR_SIZE {
            return Err(MachineError::InvalidFirmware {
                id: CHAR_FIRMWARE_ID.to_owned(),
                reason: format!(
                    "character ROM is {} bytes; expected {CHAR_SIZE}",
                    char_rom.len()
                ),
            });
        }
        let mut machine =
            Pet::new(self.model, kernal, basic, editor, char_rom).map_err(|reason| {
                MachineError::InvalidFirmware {
                    id: EDITOR_FIRMWARE_ID.into(),
                    reason,
                }
            })?;
        if let Some(old) = &self.machine {
            *machine.datasette_mut() = old.datasette().clone();
        }
        self.set_machine(Some(machine));
        self.time = MachineTime::default();
        Ok(())
    }

    /// Inject a `.prg` image into RAM and queue `RUN` so it starts itself.
    ///
    /// The first two bytes are the little-endian load address; the rest is
    /// copied there. BASIC's start-of-variables, end-of-variables and
    /// end-of-arrays pointers are then set just past the program, and `RUN` is
    /// placed in the KERNAL's keyboard buffer so the editor runs it on reaching
    /// READY.
    ///
    /// The machine must already be booted to READY. A program loading at
    /// `$0401` — the ordinary case, since that is where PET BASIC text starts —
    /// also has TXTTAB pointed at it, so a PRG saved from a machine with a
    /// different bottom of memory still runs.
    ///
    /// # Errors
    ///
    /// Returns an error when no machine is loaded, the image is too short, or
    /// the launch command would not fit the ten-character keyboard buffer.
    pub fn autoload_prg(&mut self, bytes: &[u8]) -> Result<(), String> {
        // Original 2001-8 user manual, detailed memory map: decimal
        // 122/124/126/128 are BASIC pointers, 525/527 keyboard count/buffer.
        // VICE petrom.c independently selects these for KERNAL 1.
        let original = self.model == Model::Pet2001Original8k;
        let txttab = if original { 0x007a } else { BASIC_TXTTAB };
        let pointers = if original {
            [0x007c, 0x007e, 0x0080]
        } else {
            [BASIC_VARTAB, BASIC_ARYTAB, BASIC_STREND]
        };
        let buffer = if original { 0x020f } else { KEYBOARD_BUFFER };
        let count_address = if original { 0x020d } else { KEYBOARD_COUNT };
        let machine = self.machine.as_mut().ok_or("PET not initialised")?;
        if bytes.len() < 3 {
            return Err("PRG image too short".into());
        }
        let load = u16::from(bytes[0]) | (u16::from(bytes[1]) << 8);
        for (i, &byte) in bytes[2..].iter().enumerate() {
            let offset = u16::try_from(i).map_err(|_| "PRG larger than 64 KB")?;
            machine.poke(load.wrapping_add(offset), byte);
        }
        let body = u16::try_from(bytes.len() - 2).map_err(|_| "PRG larger than 64 KB")?;
        let end = load.wrapping_add(body);

        let [lo, hi] = load.to_le_bytes();
        machine.poke(txttab, lo);
        machine.poke(txttab + 1, hi);
        let [lo, hi] = end.to_le_bytes();
        for base in pointers {
            machine.poke(base, lo);
            machine.poke(base + 1, hi);
        }

        let command = b"RUN\r";
        if command.len() > KEYBOARD_BUFFER_LEN {
            return Err("launch command longer than the keyboard buffer".into());
        }
        for (i, &byte) in command.iter().enumerate() {
            let offset = u16::try_from(i).map_err(|_| "launch command too long")?;
            machine.poke(buffer + offset, byte);
        }
        let count = u8::try_from(command.len()).map_err(|_| "launch command too long")?;
        machine.poke(count_address, count);
        Ok(())
    }

    #[must_use]
    pub fn machine(&self) -> Option<&Pet> {
        self.machine.as_ref()
    }

    pub fn machine_mut(&mut self) -> Option<&mut Pet> {
        self.machine.as_mut()
    }

    #[must_use]
    pub fn model(&self) -> Model {
        self.model
    }

    pub(crate) fn pending_prg(&self) -> Option<&[u8]> {
        self.pending_prg.as_deref()
    }
    pub(crate) fn set_pending_prg(&mut self, program: Option<Vec<u8>>) {
        self.pending_prg = program;
    }

    pub(crate) fn set_time(&mut self, time: MachineTime) {
        self.time = time;
    }

    /// Install a machine restored from a snapshot, re-deriving the host RGBA
    /// framebuffer from its live state. Replaces the cold-boot rebuild on the
    /// restore path so the resumed machine keeps its 6502/CRTC/PIA/VIA/RAM
    /// state. Mirrors `rebuild_machine`'s rgba-buffer sizing exactly so
    /// `update_rgba_framebuffer` cannot index out of bounds.
    pub(crate) fn set_machine(&mut self, machine: Option<Pet>) {
        if let Some(machine) = &machine {
            let width = machine.framebuffer_width();
            let height = machine.framebuffer_height();
            self.rgba_width = width;
            self.rgba_height = height;
            self.rgba_framebuffer = vec![0; (width * height * 4) as usize];
        }
        if machine.is_none() {
            self.rgba_width = 0;
            self.rgba_height = 0;
            self.rgba_framebuffer.clear();
        }
        self.machine = machine;
        self.update_rgba_framebuffer();
    }

    fn rebuild_machine(&mut self) {
        let machine = self.machine.as_ref().map(|machine| machine.cold_boot());
        self.set_machine(machine);
    }

    fn update_rgba_framebuffer(&mut self) {
        let Some(machine) = self.machine.as_ref() else {
            self.rgba_framebuffer.fill(0);
            return;
        };
        let width = machine.framebuffer_width();
        let height = machine.framebuffer_height();
        if (width, height) != (self.rgba_width, self.rgba_height) {
            self.rgba_width = width;
            self.rgba_height = height;
            self.rgba_framebuffer
                .resize((width * height * 4) as usize, 0);
        }
        // ARGB words to RGBA bytes.
        let (rgba, _) = self.rgba_framebuffer.as_chunks_mut::<4>();
        for (&pixel, bytes) in machine.framebuffer().iter().zip(rgba) {
            *bytes = pixel.rotate_left(8).to_be_bytes();
        }
    }
}

impl emu198x_shell::FamilyRuntime for PetRuntime {
    type Model = Model;
    fn variant_ids() -> &'static [&'static str] {
        &Model::VARIANT_IDS
    }
    fn model_from_id(id: &str) -> Option<Model> {
        Model::from_variant_id(id)
    }
    fn variant_id(model: Model) -> &'static str {
        model.variant_id()
    }
    fn profile_for(model: Model) -> MachineProfile {
        profile_for(model)
    }
    fn known_firmware(model: Model) -> &'static [emu198x_shell::KnownFirmware] {
        crate::known_firmware::known_firmware(model)
    }

    fn rom_convention() -> emu198x_shell::RomConvention {
        emu198x_shell::RomConvention {
            env_var: Some("EMU198X_PET_ROM_DIR"),
            dirs: &["commodore-pet"],
        }
    }
    fn firmware_sources(model: Model) -> Vec<emu198x_shell::FirmwareSource> {
        model.firmware_sources()
    }
    fn from_firmware(
        model: Model,
        firmware: &emu198x_shell::FirmwareSet<'_>,
    ) -> Result<Self, MachineError> {
        Self::from_firmware(model, firmware)
    }
    fn replacement(
        &self,
        model: Model,
        firmware: &emu198x_shell::FirmwareSet<'_>,
    ) -> Result<Self, MachineError> {
        let mut replacement = Self::from_firmware(model, firmware)?;
        if let (Some(old), Some(new)) = (&self.machine, &mut replacement.machine) {
            *new.datasette_mut() = old.datasette().clone();
        }
        Ok(replacement)
    }
    fn native_frame_ticks(&self) -> u64 {
        self.model.frame_ticks()
    }
}

impl PetRuntime {
    fn fitted_machine(&mut self) -> Result<&mut Pet, MachineError> {
        self.machine
            .as_mut()
            .ok_or_else(|| MachineError::MissingFirmware {
                id: KERNAL_FIRMWARE_ID.to_owned(),
            })
    }

    /// Put a tape in the deck, or a blank one to record on.
    fn load_tape(&mut self, image: &MediaImage<'_>) -> Result<(), MachineError> {
        let machine = self.fitted_machine()?;
        let loaded = if !image.writable {
            machine.load_tap_bytes(image.bytes)
        } else if image.bytes.is_empty() {
            machine.insert_blank_writable_tape();
            Ok(())
        } else {
            Err("only a blank tape can be recorded on".to_owned())
        };
        loaded.map_err(|reason| MachineError::InvalidMedia {
            slot: image.slot.as_ref().to_owned(),
            reason,
        })
    }

    /// The tape recorded by `SAVE` as TAP bytes, or `None` without a writable
    /// tape.
    ///
    /// # Errors
    ///
    /// Returns an error if the recording can't be written as TAP.
    pub fn flush_tape_image(&self) -> Result<Option<Vec<u8>>, String> {
        self.machine
            .as_ref()
            .map_or(Ok(None), |machine| machine.flush_tape_image())
    }

    fn run_window(
        &mut self,
        target: MachineTime,
        one_frame: bool,
        host: &mut HostIo<'_>,
    ) -> Result<RunResult, MachineError> {
        if self.machine.is_none() {
            return Ok(RunResult::new(self.time, StopReason::WaitingForInput));
        }

        for event in host.input_events {
            if let Some(machine) = self.machine.as_mut() {
                apply_input_event(machine, event);
            }
        }

        while self.time < target {
            let machine = self.machine.as_mut().expect("machine checked above");
            let (ticks, completed) = if one_frame {
                machine.run_native_frame()
            } else {
                (machine.run_frame(), true)
            };
            let inject_prg =
                self.pending_prg.is_some() && machine.frame_count() >= PRG_AUTOLOAD_FRAME;
            self.time = self.time.saturating_add(ticks);
            if inject_prg {
                let bytes = self.pending_prg.take().expect("checked above");
                self.autoload_prg(&bytes)
                    .map_err(|reason| MachineError::InvalidMedia {
                        slot: "program-1".to_owned(),
                        reason,
                    })?;
            }
            self.update_rgba_framebuffer();

            if !one_frame || completed {
                host.frame_sink.push_frame(FramePacket {
                    signal: None,
                    timestamp: self.time,
                    format: PixelFormat::Rgba8888,
                    width: self.rgba_width,
                    height: self.rgba_height,
                    palette: None,
                    pixels: &self.rgba_framebuffer,
                })?;
            }

            let audio = self
                .machine
                .as_mut()
                .expect("machine checked above")
                .take_audio_buffer();
            host.audio_sink.push_audio(AudioPacket {
                timestamp: self.time,
                sample_rate: AUDIO_SAMPLE_RATE,
                channels: 1,
                samples: &audio,
            })?;
            if one_frame {
                return Ok(RunResult::new(
                    self.time,
                    if completed {
                        StopReason::ReachedTarget
                    } else {
                        StopReason::NoFrame
                    },
                ));
            }
        }

        Ok(RunResult::new(self.time, StopReason::ReachedTarget))
    }
}

impl MachineCore for PetRuntime {
    fn set_machine<Q: emu198x_shell::SessionQueryProvider<Self>>(
        session: &mut emu198x_shell::HeadlessSession<Self, Q>,
        machine: &str,
    ) -> Result<emu198x_shell::VariantSwitched, emu198x_shell::LoaderError> {
        emu198x_shell::swap_variant(session, machine)
    }

    fn profile(&self) -> &MachineProfile {
        &self.profile
    }

    fn time(&self) -> MachineTime {
        self.time
    }

    fn reset(&mut self, _kind: ResetKind) {
        self.rebuild_machine();
        self.time = MachineTime::default();
    }

    fn load_media(&mut self, media: &MediaSet<'_>) -> Result<(), MachineError> {
        for image in &media.images {
            let slot = image.slot.as_ref();
            match image.kind {
                MediaKind::Program if slot == "program-1" => {
                    if image.bytes.len() < 3 {
                        return Err(MachineError::InvalidMedia {
                            slot: slot.to_owned(),
                            reason: "PRG image too short".to_owned(),
                        });
                    }
                    self.pending_prg = Some(image.bytes.to_vec());
                }
                MediaKind::Tape if slot == "tape-1" => self.load_tape(image)?,
                MediaKind::Program | MediaKind::Tape => {
                    return Err(MachineError::UnknownMediaSlot {
                        slot: slot.to_owned(),
                    });
                }
                kind => return Err(MachineError::UnsupportedMediaKind { kind }),
            }
        }
        Ok(())
    }

    fn eject_media(&mut self, slot: &str) -> Result<(), MachineError> {
        match slot {
            "tape-1" => {
                if let Some(machine) = &mut self.machine {
                    *machine.datasette_mut() = Datasette::new();
                }
                Ok(())
            }
            "program-1" => Err(MachineError::UnsupportedOperation {
                operation: "eject_media",
            }),
            _ => Err(MachineError::UnknownMediaSlot {
                slot: slot.to_owned(),
            }),
        }
    }

    /// What `SAVE` has recorded, as a `tap`.
    fn export_media(&self, slot: &str, format: &str) -> Result<Vec<u8>, MachineError> {
        let invalid = |reason: String| MachineError::InvalidMedia {
            slot: slot.to_owned(),
            reason,
        };
        if slot != "tape-1" {
            return Err(MachineError::UnknownMediaSlot {
                slot: slot.to_owned(),
            });
        }
        if format != "tap" {
            return Err(invalid("cassette recordings export as tap".to_owned()));
        }
        let deck = self.machine.as_ref().map(|machine| machine.datasette());
        if deck.is_some_and(|deck| deck.motor_on() && deck.sense_active()) {
            return Err(invalid("the tape is still running".to_owned()));
        }
        let recorded = deck.is_some_and(|deck| deck.pulse_count() != 0);
        self.flush_tape_image()
            .map_err(invalid)?
            .filter(|_| recorded)
            .ok_or_else(|| invalid("no cassette recording".to_owned()))
    }

    fn run_frame(&mut self, host: &mut HostIo<'_>) -> Result<RunResult, MachineError> {
        self.run_window(MachineTime::new(u64::MAX), true, host)
    }

    fn run_until(
        &mut self,
        target: MachineTime,
        host: &mut HostIo<'_>,
    ) -> Result<RunResult, MachineError> {
        self.run_window(target, false, host)
    }

    fn snapshot(&self) -> Result<Vec<u8>, MachineError> {
        snapshot::encode(self)
    }

    fn restore(&mut self, bytes: &[u8]) -> Result<(), MachineError> {
        snapshot::decode(self, bytes)
    }

    /// The Datasette's PLAY and STOP keys. PLAY on a blank tape is RECORD and
    /// PLAY together.
    fn command(&mut self, command: &ControlCommand) -> Result<(), MachineError> {
        if let ControlCommand::MediaTransport(command) = command {
            if command.slot != "tape-1" {
                return Err(MachineError::UnknownMediaSlot {
                    slot: command.slot.as_ref().to_owned(),
                });
            }
            let deck = self.fitted_machine()?.datasette_mut();
            match command.action {
                MediaTransportAction::Start => deck.play(),
                MediaTransportAction::Stop => deck.stop(),
                _ => {
                    return Err(MachineError::UnsupportedOperation {
                        operation: "media-transport",
                    });
                }
            }
            return Ok(());
        }
        Err(MachineError::UnsupportedOperation {
            operation: command.operation_name(),
        })
    }

    fn display(&self) -> Option<Display> {
        Some(Display::Monitor { aspect: 4.0 / 3.0 })
    }

    fn capabilities(&self) -> CapabilitySet {
        self.profile.capabilities.clone()
    }
    emu198x_shell::debug_target_hooks!();
    fn keyboard_target(&self) -> Option<&dyn emu198x_shell::KeyboardTarget> {
        self.machine
            .is_some()
            .then_some(&KEYBOARD as &dyn emu198x_shell::KeyboardTarget)
    }
}

emu198x_shell::impl_6502_debug_primitives!(PetRuntime);

#[cfg(test)]
mod typing_tests {
    use super::KEYBOARD;
    use emu198x_shell::KeyboardTarget;

    /// The times come from the real ROM; `tests/typed_program.rs` checks them.
    #[test]
    fn typed_text_waits_for_the_rom() {
        assert_eq!(KEYBOARD.catch_up_frames('A', 200), 0);
        assert!(KEYBOARD.catch_up_frames('\n', 0) >= 5);
        assert!(KEYBOARD.catch_up_frames('\n', 74) >= 45);
    }
}
