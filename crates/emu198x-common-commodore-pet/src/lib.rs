//! Shared PET board wiring; concrete owners select one physical configuration.
//!
//! Cassette port 1 hangs off PIA #1 and the VIA:
//!
//! | Line | Pin |
//! |------|-----|
//! | Motor, low to run | PIA #1 CB2 |
//! | Sense, low with a key down | PIA #1 PA4 |
//! | Read, falling edge | PIA #1 CA1 |
//! | Write | VIA PB3 |
//!
//! Sources: Raeto West, *Programming the PET/CBM* (COMPUTE!, 1982), the PIA and
//! VIA tables in chapter 14, for the pins; *PET 2001-8 Personal Computer User Manual*
//! (Commodore, 1978), "Tape cassette operation for files", for the one sense
//! switch and the write line both ports share. Port 2 is not modelled: its
//! motor is VIA PB4, its sense PIA #1 PA5 and its read line VIA CB1.

pub mod input;
mod keyboard;
pub mod owner;
mod video;
pub use video::Board;
use video::{Stretch, Video};

pub use input::PetKey;
pub use keyboard::KeyboardState;

pub use emu198x_mos_6502::M6502;

use emu198x_commodore_datasette::Datasette;
use emu198x_mos_pia_6520::Pia6520;
use emu198x_mos_via_6522::Via6522;
use format198x_commodore_c64_tap::{TapSystem, TapVideo, encode_tap, parse_tap};
use serde::{Deserialize, Serialize};
use serde_big_array::BigArray;

pub const ACTIVE_WIDTH_40: u32 = 320;
pub const ACTIVE_WIDTH_80: u32 = 640;
pub const ACTIVE_HEIGHT: u32 = 200;

/// Border thickness around the active text display. The PET's
/// monochrome display always shows black around the active region; the
/// original 2001 is white, later owners green. No programmable border colour.
pub const BORDER_LEFT: u32 = 32;
pub const BORDER_RIGHT: u32 = 32;
pub const BORDER_TOP: u32 = 24;
pub const BORDER_BOTTOM: u32 = 24;

pub const SCREEN_WIDTH_40: u32 = ACTIVE_WIDTH_40 + BORDER_LEFT + BORDER_RIGHT;
pub const SCREEN_WIDTH_80: u32 = ACTIVE_WIDTH_80 + BORDER_LEFT + BORDER_RIGHT;
pub const SCREEN_HEIGHT: u32 = ACTIVE_HEIGHT + BORDER_TOP + BORDER_BOTTOM;

/// Φ2 machine clock: 1 MHz, one tick per [`Pet::tick`].
const CPU_CLOCK_HZ: u64 = 1_000_000;
/// Host audio output rate for the CB2 piezo, matching the runtime's declared
/// `AudioPacket` sample rate.
const AUDIO_SAMPLE_RATE: u64 = 48_000;

/// Commodore PET machine.
#[derive(Serialize, Deserialize)]
pub struct Pet {
    cpu: M6502,
    ram: Vec<u8>,
    #[serde(with = "BigArray")]
    video_ram: [u8; 0x0800],
    basic_rom: Vec<u8>,
    editor_rom: Vec<u8>,
    kernal_rom: Vec<u8>,
    char_rom: Vec<u8>,
    video: Video,
    board: Board,
    pia: Pia6520,
    /// Onboard IEEE-488 data/control PIA, including its live IRQ state.
    pia2: Pia6520,
    via: Via6522,
    /// The tape deck on cassette port 1.
    datasette: Datasette,
    keyboard: KeyboardState,
    pressed_keys: Vec<PetKey>,
    framebuffer: Vec<u32>,
    screen_chars: u32,
    screen_width_px: u32,
    frame_complete: bool,
    /// Undelivered waveform samples are part of exact restored state.
    audio_buffer: Vec<f32>,
    /// Fractional accumulator converting the 1 MHz Φ2 clock to the 48 kHz
    /// output rate: one sample is emitted each time it crosses
    /// [`CPU_CLOCK_HZ`].
    #[serde(default)]
    audio_accum: u64,
    master_clock: u64,
    frame_count: u64,
}

impl Pet {
    /// Cold-boot with the installed firmware and the selected display profile.
    #[must_use]
    pub fn cold_boot(&self) -> Self {
        let mut machine = Self::new(
            self.kernal_rom.clone(),
            self.basic_rom.clone(),
            self.editor_rom.clone(),
            self.char_rom.clone(),
            self.board,
        );
        // The deck has its own keys, so a reset leaves the tape where it is.
        machine.datasette = self.datasette.clone();
        machine
    }

    /// Construct shared state. Fixed owners validate board-specific ROM sizes.
    pub fn new(
        kernal_rom: Vec<u8>,
        basic_rom: Vec<u8>,
        editor_rom: Vec<u8>,
        char_rom: Vec<u8>,
        board: Board,
    ) -> Self {
        let screen_chars = board.columns();
        let screen_width_px = if screen_chars >= 80 {
            SCREEN_WIDTH_80
        } else {
            SCREEN_WIDTH_40
        };
        let video = Video::new(board);
        // Run the 6502 reset sequence so the first fetch comes from the KERNAL
        // reset vector ($FFFC); without it the CPU powers on at PC=$0000,
        // executes the BRK there, and never cold-starts (the screen sticks on
        // the uninitialised "@" grid).
        let mut cpu = M6502::new();
        cpu.reset();
        Self {
            cpu,
            ram: vec![0; board.ram_bytes()],
            video_ram: [0; 0x0800],
            basic_rom,
            editor_rom,
            kernal_rom,
            char_rom,
            video,
            board,
            pia: Pia6520::new(),
            pia2: Pia6520::new(),
            via: Via6522::new(),
            datasette: Datasette::new(),
            keyboard: KeyboardState::new(),
            pressed_keys: Vec::new(),
            framebuffer: vec![
                0xFF00_0000;
                (screen_width_px * (board.active_height() + BORDER_TOP + BORDER_BOTTOM))
                    as usize
            ],
            screen_chars,
            screen_width_px,
            frame_complete: false,
            audio_buffer: Vec::new(),
            audio_accum: 0,
            master_clock: 0,
            frame_count: 0,
        }
    }

    /// Run one full frame and return the number of CPU cycles executed.
    /// Bounded frame step; false means the safety budget expired.
    pub fn run_native_frame(&mut self) -> (u64, bool) {
        let start = self.master_clock;
        self.take_frame_complete();
        let mut completed = false;
        let end = start + 30_000;
        while self.master_clock < end {
            let quiet = u64::from(self.quiet_cycles()).min(end - self.master_clock);
            if quiet >= 2 {
                self.run_ahead(quiet as u32);
                continue;
            }
            self.tick();
            if self.take_frame_complete() {
                completed = true;
                break;
            }
        }
        self.frame_count += u64::from(completed);
        (self.master_clock - start, completed)
    }

    pub fn run_frame(&mut self) -> u64 {
        self.run_native_frame().0
    }

    fn tick(&mut self) {
        self.master_clock += 1;
        self.tick_display(self.via.ca2_out);
        let sync = self.video.retrace_level();
        self.update_ieee_lines(sync);
        self.set_datasette_lines();
        self.pia.set_ca1(!self.datasette.advance_phi2_cycle());
        self.via.tick();
        self.run_audio(1);
        self.pia.set_cb1(sync);
        self.cpu.irq = self.pia.irq_pending() || self.pia2.irq_pending() || self.via.irq;
        self.cpu.tick();
        self.access_bus();
    }

    /// Serve the CPU's access for the current cycle.
    fn access_bus(&mut self) {
        if self.cpu.rw {
            self.cpu.data_in = self.mem_read(self.cpu.addr);
        } else {
            self.mem_write(self.cpu.addr, self.cpu.data);
            if self.board == Board::Pet2001Original8k {
                self.cpu.data_in = self.cpu.data; // retain the last driven bus value
            }
        }
    }

    /// Give the deck the levels of its motor and write lines.
    ///
    /// A pin the software has not made an output floats high.
    fn set_datasette_lines(&mut self) {
        self.datasette.set_motor_on(self.motor_line());
        self.datasette
            .set_write_line(self.via.port_b_drive_state() & 0x08 != 0);
    }

    /// Whether the computer is running the deck's motor.
    fn motor_line(&self) -> bool {
        self.pia.cb2_output() == Some(false)
    }

    /// Put a TAP image in the deck, at its start.
    ///
    /// Tapes marked for the C64 are accepted. TAP files only began to name
    /// their computer in the format's later revisions, so a PET tape can carry
    /// the C64's zero.
    ///
    /// # Errors
    ///
    /// Returns an error if the image is malformed or names another computer.
    pub fn load_tap_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let image = parse_tap(bytes).map_err(|reason| reason.to_string())?;
        if !matches!(image.system, TapSystem::Pet | TapSystem::C64) {
            return Err(format!(
                "expected a PET TAP image, found {:?}",
                image.system
            ));
        }
        self.datasette.load_tap(image);
        Ok(())
    }

    /// Put a blank tape in the deck for a `SAVE`.
    /// [`Self::flush_tape_image`] returns what is recorded on it.
    pub fn insert_blank_writable_tape(&mut self) {
        // Every PET runs at 1 MHz, so the video standard says nothing here.
        self.datasette
            .insert_blank_writable_tape(TapSystem::Pet, TapVideo::Pal);
    }

    /// The recorded tape as TAP bytes, or `None` without a writable tape.
    ///
    /// # Errors
    ///
    /// Returns an error if the recording can't be written as TAP.
    pub fn flush_tape_image(&self) -> Result<Option<Vec<u8>>, String> {
        self.datasette
            .recorded_tap_image()
            .map(encode_tap)
            .transpose()
            .map_err(|err| format!("cannot write the recorded tape: {err}"))
    }

    /// The tape deck.
    #[must_use]
    pub fn datasette(&self) -> &Datasette {
        &self.datasette
    }

    /// The tape deck, for its keys and its tape.
    pub fn datasette_mut(&mut self) -> &mut Datasette {
        &mut self.datasette
    }

    /// How many of the coming cycles leave the retrace line alone and don't
    /// end the frame, if the CPU touches no chip. The PIAs' interrupts hold
    /// still for them, so there are none while the tape moves.
    fn quiet_cycles(&mut self) -> u32 {
        // Lines the CPU changed in its last cycle reach the chips first.
        let sync = self.video.retrace_level();
        self.update_ieee_lines(sync);
        self.set_datasette_lines();
        let motor = self.motor_line();
        if motor != self.datasette.motor_on() || (motor && self.datasette.sense_active()) {
            return 0;
        }
        // What an idle deck leaves its read line at.
        self.pia.set_ca1(true);
        self.pia.set_cb1(sync);
        self.video.quiet_ticks()
    }

    /// Run the CPU for up to `cycles`, which must all be
    /// [quiet](Self::quiet_cycles), then bring the display up to it. The VIA
    /// falls behind as well while it can only count its timers. Otherwise it
    /// keeps step, as it does while it plays a tone.
    ///
    /// It stops early at an access to a chip. The others catch up first, so
    /// it happens in its own cycle. The display also catches up before a
    /// write to the memory it is showing.
    fn run_ahead(&mut self, cycles: u32) {
        let via_quiet = self.via.quiet_ticks();
        let via_waits = via_quiet >= 2;
        let cycles = if via_waits {
            cycles.min(via_quiet)
        } else {
            cycles
        };
        let pia_irq = self.pia.irq_pending() || self.pia2.irq_pending();
        self.cpu.irq = pia_irq || self.via.irq;
        let mut drawn = 0;
        let mut ran = 0;
        while ran < cycles {
            ran += 1;
            self.master_clock += 1;
            if !via_waits {
                let bank = self.via.ca2_out;
                self.via.tick();
                if self.via.ca2_out != bank {
                    // This cycle's character came before the change.
                    self.run_display(ran - drawn, bank);
                    drawn = ran;
                }
                self.run_audio(1);
                self.cpu.irq = pia_irq || self.via.irq;
            }
            self.cpu.tick();
            match self.cpu.addr {
                0xE800..=0xEFFF => break,
                0x8000..=0x8FFF if !self.cpu.rw => {
                    self.run_display(ran - drawn, self.via.ca2_out);
                    drawn = ran;
                    self.access_bus();
                }
                _ if self.cpu.rw => self.cpu.data_in = self.read_bus(self.cpu.addr),
                _ => self.access_bus(),
            }
        }
        self.run_display(ran - drawn, self.via.ca2_out);
        if via_waits {
            self.via.run(ran);
            self.run_audio(ran);
        }
        if matches!(self.cpu.addr, 0xE800..=0xEFFF) {
            self.access_bus();
        }
    }

    /// Resolve the onboard drivers with no external IEEE devices attached.
    /// Primary: Commodore PET common logic 320130, PIA2/VIA/MC3446 wiring.
    /// Implementation cross-check: VICE 3.10 petpia2.c and petvia.c.
    fn update_ieee_lines(&mut self, sync: bool) {
        let via = self.via.port_b_drive_state();
        let nrfd = via & 2 != 0;
        let atn = via & 4 != 0;
        // Existing PIA supports its firmware-used set/reset outputs. Pulse
        // and handshake output phases remain a shared chip limitation.
        let ndac = self.pia2.cra() & 0x20 == 0 || self.pia2.cra() & 8 != 0;
        let dav = self.pia2.cb2_output().unwrap_or(true);
        let eoi = self.pia.cra() & 0x20 == 0 || self.pia.cra() & 8 != 0;
        let data = self.pia2.port_b_output() | !self.pia2.ddr_b();
        self.pia2.set_port_a_input(data);
        self.pia2.set_ca1(atn);
        self.pia2.set_cb1(true); // SRQ released on the disconnected bus
        self.pia.set_port_a_input(
            if eoi { 0xff } else { !0x40 }
                & if self.datasette.sense_active() {
                    !0x10
                } else {
                    0xff
                },
        );
        self.via.pb_in = (if ndac { 0xff } else { !1 })
            & if sync { 0xff } else { !0x20 }
            & if nrfd { 0xff } else { !0x40 }
            & if dav { 0xff } else { !0x80 };
    }

    /// Sample the piezo speaker into the audio buffer, downsampling the 1 MHz
    /// Φ2 clock to the 48 kHz output rate with a fractional accumulator.
    ///
    /// The PET's only sound source is a piezo disc on the VIA's CB2 line. BASIC
    /// tones come from the shift register in free-running output mode, which
    /// rotates the SR pattern onto CB2 at the T2 rate — T2 sets the pitch, the
    /// SR byte the timbre — but CB2 driven directly from the PCR clicks the
    /// disc just as well, and both resolve to `cb2_out`.
    fn run_audio(&mut self, cycles: u32) {
        self.audio_accum += AUDIO_SAMPLE_RATE * u64::from(cycles);
        while self.audio_accum >= CPU_CLOCK_HZ {
            self.audio_accum -= CPU_CLOCK_HZ;
            let sample = if self.via.cb2_out { 0.5 } else { -0.5 };
            self.audio_buffer.push(sample);
        }
    }

    /// Drain the piezo waveform accumulated since the last call (the runtime
    /// pushes it into an `AudioPacket` each frame).
    pub fn take_audio_buffer(&mut self) -> Vec<f32> {
        core::mem::take(&mut self.audio_buffer)
    }

    /// Draw `cycles` clocks, as that many [`tick_display`](Self::tick_display)
    /// calls would.
    /// `bank` is the character bank the VIA's CA2 selects.
    fn run_display(&mut self, mut cycles: u32, bank: bool) {
        while cycles != 0 {
            let Some(stretch) = self.video.run_along_line(cycles) else {
                self.tick_display(bank);
                cycles -= 1;
                continue;
            };
            self.draw_stretch(&stretch, bank);
            cycles -= stretch.count;
        }
    }

    /// Draw several characters along one line.
    fn draw_stretch(&mut self, stretch: &Stretch, bank: bool) {
        let beam = &stretch.first;
        let height = self.framebuffer_height() - BORDER_BOTTOM;
        let y = BORDER_TOP + u32::from(beam.y);
        if y >= height {
            return;
        }
        let pairs = if self.board == Board::Pet8032 { 2 } else { 1 };
        let left = BORDER_LEFT + u32::from(beam.x) * pairs * 8;
        let edge = self.screen_width_px - BORDER_RIGHT;
        if left >= edge {
            return;
        }
        let right = edge.min(left + stretch.count * pairs * 8);
        let row = (y * self.screen_width_px) as usize;
        let line = row + left as usize..row + right as usize;
        let original = self.board == Board::Pet2001Original8k;
        let blanked = original && self.pia.cra() & 0x28 == 0x20;
        if !beam.display || blanked || beam.ra >= 8 {
            self.framebuffer[line].fill(0xff00_0000);
            return;
        }
        let crtc = !self.board.is_discrete();
        let ink = if original { 0xffff_ffff } else { 0xff00_ff00 };
        let bank = usize::from(bank) * 1024 + usize::from(beam.ra);
        for (character, cell) in self.framebuffer[line].chunks_mut(8).enumerate() {
            let ma = beam.ma.wrapping_add((character / pairs as usize) as u16);
            let half = character % pairs as usize;
            let address = (usize::from(ma) * pairs as usize + half) & self.board.video_mask();
            let code = self.video_ram[address];
            let byte = self.char_rom.get(bank + usize::from(code & 0x7f) * 8);
            let byte = byte.copied().unwrap_or(0);
            let reverse = crtc && ma & 0x1000 == 0;
            let glyph = if (code & 0x80 != 0) ^ reverse {
                !byte
            } else {
                byte
            };
            for (pixel, out) in cell.iter_mut().enumerate() {
                *out = if glyph & (0x80 >> pixel) != 0 {
                    ink
                } else {
                    0xff00_0000
                };
            }
        }
    }

    fn tick_display(&mut self, bank: bool) {
        let beam = self.video.tick();
        self.frame_complete |= beam.frame;
        let pairs = if self.board == Board::Pet8032 { 2 } else { 1 };
        for half in 0..pairs {
            let address = (usize::from(beam.ma) * pairs + half) & self.board.video_mask();
            let code = self.video_ram[address];
            let bank = usize::from(bank) * 1024;
            let inverse = (code & 0x80 != 0) ^ beam.reverse;
            let original_blanked = self.board == Board::Pet2001Original8k
                && self.pia.cra() & 0x20 != 0
                && self.pia.cra() & 8 == 0;
            let glyph = if !beam.display || original_blanked {
                0
            } else if beam.ra < 8 {
                let byte = self
                    .char_rom
                    .get(bank + usize::from(code & 0x7f) * 8 + usize::from(beam.ra))
                    .copied()
                    .unwrap_or(0);
                if inverse { !byte } else { byte }
            } else {
                0
            };
            let y = BORDER_TOP + u32::from(beam.y);
            let x = BORDER_LEFT + (u32::from(beam.x) * pairs as u32 + half as u32) * 8;
            if y >= self.framebuffer_height() - BORDER_BOTTOM {
                continue;
            }
            for pixel in 0..8 {
                if x + pixel >= self.screen_width_px - BORDER_RIGHT {
                    break;
                }
                let on = glyph & (0x80 >> pixel) != 0;
                self.framebuffer[(y * self.screen_width_px + x + pixel) as usize] = if on {
                    if self.board == Board::Pet2001Original8k {
                        0xffff_ffff
                    } else {
                        0xff00_ff00
                    }
                } else {
                    0xff00_0000
                };
            }
        }
    }

    /// Reject forged board metadata and inconsistent allocations before binding.
    pub fn validate(&self, board: Board) -> Result<(), String> {
        let basic_len = if board.is_discrete() { 8192 } else { 12288 };
        if self.keyboard.rows() != self.contacts().rows()
            || self.ram.len() != board.ram_bytes()
            || self.board != board
            || !self.video.matches(board)
            || self.screen_chars != board.columns()
            || self.screen_width_px
                != if board == Board::Pet8032 {
                    SCREEN_WIDTH_80
                } else {
                    SCREEN_WIDTH_40
                }
            || self.framebuffer.len() != (self.screen_width_px * self.framebuffer_height()) as usize
            || self.kernal_rom.len() != 4096
            || self.basic_rom.len() != basic_len
            || self.editor_rom.len() != 2048
            || self.char_rom.len() != 2048
            || self.audio_accum >= CPU_CLOCK_HZ
            || self.audio_buffer.iter().any(|v| !v.is_finite())
        {
            return Err("PET state does not match its physical board or firmware layout".into());
        }
        Ok(())
    }

    /// The immutable board identity used to validate restored state.
    pub const fn board(&self) -> Board {
        self.board
    }

    fn take_frame_complete(&mut self) -> bool {
        let v = self.frame_complete;
        self.frame_complete = false;
        v
    }

    fn update_keyboard(&mut self) {
        // PIA #1 port A drives the binary row number (0-9); port B reads
        // that row's column lines.
        let row = self.pia.port_a_output() & 0x0F;
        let columns = self.keyboard.read_row(row);
        self.pia.set_port_b_input(columns);
    }

    fn mem_read(&mut self, addr: u16) -> u8 {
        self.update_ieee_lines(self.video.retrace_level());
        self.read_bus(addr)
    }

    fn read_bus(&mut self, addr: u16) -> u8 {
        if self.board == Board::Pet2001Original8k && (0xe800..=0xefff).contains(&addr) {
            // Common 320130 sheet 1: independent select bits, so more than
            // one chip can drive a read. No CRTC is fitted on this board.
            let mut value = 0xff;
            if addr & 0x10 != 0 {
                self.update_keyboard();
                value &= self.pia.read((addr & 3) as u8);
            }
            if addr & 0x20 != 0 {
                value &= self.pia2.read((addr & 3) as u8);
            }
            if addr & 0x40 != 0 {
                value &= self.via.read((addr & 15) as u8);
            }
            return if addr & 0x70 == 0 {
                self.cpu.data_in
            } else {
                value
            };
        }
        match addr {
            0x0000..=0x7FFF if usize::from(addr) < self.board.ram_bytes() => {
                self.ram[addr as usize]
            }
            0x0000..=0x7fff => self.cpu.data_in,
            0x8800..=0x8fff if self.board == Board::Pet2001Original8k => {
                self.video_ram[usize::from(addr & 0x3ff)]
            }
            0x8000..=0x87FF => self.video_ram[(addr as usize) & self.board.video_mask()],
            0x8800..=0x8FFF => 0xFF,
            0x9000..=0xbfff if self.board == Board::Pet2001Original8k => self.cpu.data_in,
            0x9000..=0xAFFF => 0xFF,
            0xB000..=0xDFFF => {
                let Some(offset) = addr.checked_sub(self.board.basic_start()) else {
                    return 0xff;
                };
                let offset = usize::from(offset);
                self.basic_rom.get(offset).copied().unwrap_or(0xFF)
            }
            0xE000..=0xE7FF => {
                let offset = (addr - 0xE000) as usize;
                self.editor_rom.get(offset).copied().unwrap_or(0xFF)
            }
            0xE810..=0xE81F => {
                self.update_keyboard();
                self.pia.read((addr & 0x03) as u8)
            }
            0xE820..=0xE82F => self.pia2.read((addr & 3) as u8),
            0xE840..=0xE84F => self.via.read((addr & 0x0F) as u8),
            0xE880 => self.video.read_status(),
            0xE881 => self.video.read_data(),
            0xE800..=0xEFFF => 0xFF,
            0xF000..=0xFFFF => {
                let offset = (addr - 0xF000) as usize;
                self.kernal_rom.get(offset).copied().unwrap_or(0xFF)
            }
        }
    }

    fn mem_write(&mut self, addr: u16, value: u8) {
        if self.board == Board::Pet2001Original8k && (0xe800..=0xefff).contains(&addr) {
            if addr & 0x10 != 0 {
                self.pia.write((addr & 3) as u8, value);
            }
            if addr & 0x20 != 0 {
                self.pia2.write((addr & 3) as u8, value);
            }
            if addr & 0x40 != 0 {
                self.via.write((addr & 15) as u8, value);
            }
            return;
        }
        match addr {
            0x0000..=0x7FFF if usize::from(addr) < self.board.ram_bytes() => {
                self.ram[addr as usize] = value
            }
            0x8800..=0x8fff if self.board == Board::Pet2001Original8k => {
                self.video_ram[usize::from(addr & 0x3ff)] = value
            }
            0x8000..=0x87FF => self.video_ram[(addr as usize) & self.board.video_mask()] = value,
            0xE810..=0xE81F => self.pia.write((addr & 0x03) as u8, value),
            0xE820..=0xE82F => self.pia2.write((addr & 3) as u8, value),
            0xE840..=0xE84F => self.via.write((addr & 0x0F) as u8, value),
            0xE880 => self.video.write_address(value),
            0xE881 => {
                self.video.write_data(value);
                self.framebuffer.resize(
                    (self.screen_width_px * self.framebuffer_height()) as usize,
                    0xff00_0000,
                );
            }
            _ => {}
        }
    }

    #[must_use]
    pub fn framebuffer(&self) -> &[u32] {
        &self.framebuffer
    }

    #[must_use]
    pub fn framebuffer_width(&self) -> u32 {
        self.screen_width_px
    }

    #[must_use]
    pub fn framebuffer_height(&self) -> u32 {
        self.video.height() + BORDER_TOP + BORDER_BOTTOM
    }

    pub fn press_key(&mut self, key: PetKey) {
        if !self.pressed_keys.contains(&key) {
            self.pressed_keys.push(key);
        }
        self.update_contacts();
    }
    pub fn release_key(&mut self, key: PetKey) {
        self.pressed_keys.retain(|held| *held != key);
        self.update_contacts();
    }
    pub fn release_all_keys(&mut self) {
        self.pressed_keys.clear();
        self.update_contacts();
    }
    fn contacts(&self) -> KeyboardState {
        let mut keyboard = KeyboardState::new();
        for &key in &self.pressed_keys {
            let ((row, col), shift) = if self.board == Board::Pet8032 {
                key.business_contact()
            } else {
                (key.matrix(), false)
            };
            keyboard.set_key(row, col, true);
            if shift {
                keyboard.set_key(6, 0, true);
            }
        }
        keyboard
    }

    fn update_contacts(&mut self) {
        self.keyboard = self.contacts();
    }

    #[must_use]
    pub fn peek_memory(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x7FFF if usize::from(addr) < self.board.ram_bytes() => {
                self.ram[addr as usize]
            }
            0x8800..=0x8fff if self.board == Board::Pet2001Original8k => {
                self.video_ram[usize::from(addr & 0x3ff)]
            }
            0x8000..=0x87FF => self.video_ram[(addr as usize) & self.board.video_mask()],
            0xB000..=0xDFFF => self
                .basic_rom
                .get(
                    addr.checked_sub(self.board.basic_start())
                        .map_or(usize::MAX, usize::from),
                )
                .copied()
                .unwrap_or(0xFF),
            0xE000..=0xE7FF => self
                .editor_rom
                .get((addr - 0xE000) as usize)
                .copied()
                .unwrap_or(0xFF),
            0xF000..=0xFFFF => self
                .kernal_rom
                .get((addr - 0xF000) as usize)
                .copied()
                .unwrap_or(0xFF),
            _ => 0xFF,
        }
    }

    #[must_use]
    pub fn cpu(&self) -> &M6502 {
        &self.cpu
    }

    pub fn cpu_mut(&mut self) -> &mut M6502 {
        &mut self.cpu
    }

    #[must_use]
    pub fn master_clock(&self) -> u64 {
        self.master_clock
    }

    #[must_use]
    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }
}

impl Pet {
    /// Read one byte with no side effects (alias of `peek_memory`).
    #[must_use]
    pub fn peek(&self, addr: u16) -> u8 {
        self.peek_memory(addr)
    }

    /// Write one byte through the bus (RAM accepts it; ROM ignores it).
    pub fn poke(&mut self, addr: u16, value: u8) {
        self.mem_write(addr, value);
    }

    /// Run exactly one whole 6502 instruction, returning the clocks it
    /// consumed. A safety cap prevents an unbounded spin.
    pub fn step_instruction(&mut self) -> u64 {
        let mut ticks = 0u64;
        while self.cpu.instruction_complete() && ticks < 4096 {
            self.tick();
            ticks += 1;
        }
        while !self.cpu.instruction_complete() && ticks < 4096 {
            self.tick();
            ticks += 1;
        }
        ticks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use emu198x_commodore_datasette::MOTOR_DELAY_CYCLES;
    use format198x_commodore_c64_tap::TapImage;

    struct Random(u32);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 >> 8) as usize % limit
        }

        fn byte(&mut self) -> u8 {
            self.below(256) as u8
        }

        fn pick(&mut self, from: &[u8]) -> u8 {
            from[self.below(from.len())]
        }
    }

    /// A KERNAL that draws, pokes the chips and counts in a loop, with an
    /// interrupt routine that acknowledges every source. With a `tape`, it
    /// mostly leaves the motor running.
    fn random_kernal(random: &mut Random, board: Board, tape: bool) -> Vec<u8> {
        let store = |code: &mut Vec<u8>, value: u8, addr: u16| {
            code.extend([0xA9, value, 0x8D, addr as u8, (addr >> 8) as u8]);
        };
        let mut code = vec![0x78, 0xD8, 0xA2, 0xFF, 0x9A]; // SEI, CLD, LDX #$FF, TXS
        store(&mut code, 0x3D, 0xE813); // retrace interrupt on
        store(&mut code, 0xC0 | random.byte() & 0x7F, 0xE84E);
        store(&mut code, random.byte() & 0x1F, 0xE845);
        code.push(0x58); // CLI
        let top = code.len();
        while code.len() < 0xC00 {
            match random.below(16) {
                // Screen writes, one at a time and in runs.
                0..=2 => {
                    let addr = 0x8000 + random.below(0xD00) as u16;
                    store(&mut code, random.byte(), addr);
                }
                3 => {
                    let addr = 0x8000 + random.below(0xD00) as u16;
                    let [low, high] = addr.to_le_bytes();
                    // LDX #n; loop: TXA; STA addr,X; DEX; BNE loop
                    code.extend([0xA2, random.byte(), 0x8A, 0x9D, low, high, 0xCA, 0xD0, 0xF9]);
                }
                4 | 5 => {
                    let low = 0x40 | random.below(16) as u8;
                    code.extend([0xAD, low, 0xE8]);
                }
                6 => {
                    let low = random.pick(&[0x10, 0x11, 0x12, 0x13, 0x20, 0x21, 0x22, 0x23]);
                    code.extend([0xAD, low, 0xE8]);
                }
                7 => {
                    // Timers and shift register, with short counts.
                    let low = random.pick(&[0x44, 0x46, 0x48, 0x4A]);
                    store(&mut code, random.byte(), 0xE800 | u16::from(low));
                    store(&mut code, random.pick(&[0, 0, 1, 3]), 0xE845);
                    store(&mut code, random.pick(&[0, 0, 1, 2]), 0xE849);
                }
                8 => {
                    let low = random.pick(&[0x40, 0x41, 0x42, 0x4B, 0x4C, 0x4E]);
                    store(&mut code, random.byte(), 0xE800 | u16::from(low));
                }
                9 => {
                    let low = random.pick(&[0x10, 0x12, 0x20, 0x22]);
                    store(&mut code, random.byte(), 0xE800 | u16::from(low));
                }
                10 => {
                    let low = random.pick(&[0x11, 0x13, 0x13, 0x21, 0x23]);
                    let mut value = 0x04 | random.byte() & 0x3F;
                    if tape && low == 0x13 && random.below(64) != 0 {
                        value = value & 0x07 | 0x30;
                    }
                    store(&mut code, value, 0xE800 | u16::from(low));
                }
                11 if !board.is_discrete() => {
                    let (reg, value) = match random.below(8) {
                        0 => (0, 40 + random.below(90) as u8),
                        1 => (1, 20 + random.below(30) as u8),
                        2 => (6, 10 + random.below(18) as u8),
                        3 => (7, 20 + random.below(8) as u8),
                        4 => (9, 5 + random.below(6) as u8),
                        5 => (12, random.byte() & 0x3F),
                        6 => (13, random.byte()),
                        _ => (14, random.byte()),
                    };
                    store(&mut code, reg, 0xE880);
                    store(&mut code, value, 0xE881);
                    code.extend([0xAD, random.pick(&[0x80, 0x81]), 0xE8]);
                }
                12 => code.extend([0xE6, random.byte()]), // INC zero page
                13 => code.extend([0x48, 0x68, 0x4D, random.byte(), 0x04]),
                _ => {
                    // LDX #n; loop: DEX; BNE loop
                    code.extend([0xA2, random.byte(), 0xCA, 0xD0, 0xFD]);
                }
            }
        }
        code.push(0x58);
        let [low, high] = (0xF000 + top as u16).to_le_bytes();
        code.extend([0x4C, low, high]);
        code.resize(0xE00, 0xEA);
        // PHA; LDA $E812; LDA $E822; LDA $E810; LDA $E820; LDA #$7F;
        // STA $E84D; INC $0400; PLA; RTI
        code.extend([0x48, 0xAD, 0x12, 0xE8, 0xAD, 0x22, 0xE8, 0xAD, 0x10, 0xE8]);
        code.extend([0xAD, 0x20, 0xE8, 0xA9, 0x7F, 0x8D, 0x4D, 0xE8]);
        code.extend([0xEE, 0x00, 0x04, 0xD0, 0x03, 0xEE, 0x01, 0x04, 0x68, 0x40]);
        code.resize(0x1000, 0xEA);
        code[0xFFA..].copy_from_slice(&[0x00, 0xFE, 0x00, 0xF0, 0x00, 0xFE]);
        code
    }

    #[test]
    fn running_ahead_matches_ticking() {
        let (mut interrupts, mut ink, mut sounds, mut capped, mut frames) = (0, 0, 0, 0, 0);
        let (mut read, mut recorded) = (0, 0);
        for seed in 1..=48 {
            let mut random = Random(0x9E37_79B1_u32.wrapping_mul(seed));
            let board = [
                Board::Pet2001Original8k,
                Board::Pet2001n32k,
                Board::Pet4032,
                Board::Pet8032,
            ][seed as usize % 4];
            // An empty deck, a tape to play or a blank one to record on.
            let deck = seed / 4 % 3;
            let kernal = random_kernal(&mut random, board, deck != 0);
            let chars = (0..2048).map(|_| random.byte()).collect();
            let basic = vec![0xEA; if board.is_discrete() { 0x2000 } else { 0x3000 }];
            let mut ran = Pet::new(kernal, basic, vec![0xEA; 0x800], chars, board);
            if deck == 1 {
                ran.datasette.load_tap(TapImage {
                    version: 1,
                    system: TapSystem::Pet,
                    video: TapVideo::Pal,
                    pulses: (0..2_000).map(|_| 1 + random.below(900) as u32).collect(),
                });
            } else if deck == 2 {
                ran.insert_blank_writable_tape();
            }
            ran.datasette.play();
            let mut ticked = ran.cold_boot();
            for frame in 0..40 {
                if random.below(6) == 0 {
                    let play = random.below(3) != 0;
                    for pet in [&mut ran, &mut ticked] {
                        if play {
                            pet.datasette.play();
                        } else {
                            pet.datasette.stop();
                        }
                    }
                }
                if random.below(3) == 0 {
                    let key = [PetKey::A, PetKey::E, PetKey::H, PetKey::K][random.below(4)];
                    let release = random.below(2) == 0;
                    for pet in [&mut ran, &mut ticked] {
                        pet.release_all_keys();
                        if !release {
                            pet.press_key(key);
                        }
                    }
                }
                let start = ticked.master_clock;
                let mut completed = false;
                for _ in 0..30_000 {
                    ticked.tick();
                    if ticked.take_frame_complete() {
                        completed = true;
                        break;
                    }
                }
                ticked.frame_count += u64::from(completed);
                let want = (ticked.master_clock - start, completed);
                assert_eq!(ran.run_native_frame(), want, "seed {seed}, frame {frame}");
                let sound = ticked.take_audio_buffer();
                sounds += sound.windows(2).filter(|pair| pair[0] != pair[1]).count();
                assert!(
                    ran.take_audio_buffer() == sound,
                    "seed {seed}, frame {frame}: sound"
                );
                assert!(
                    ran.framebuffer == ticked.framebuffer,
                    "seed {seed}, frame {frame}: picture"
                );
                assert!(
                    postcard::to_allocvec(&ran).expect("encode")
                        == postcard::to_allocvec(&ticked).expect("encode"),
                    "seed {seed}, frame {frame}: saved state"
                );
                capped += u32::from(!completed);
                frames += u32::from(completed);
            }
            interrupts += u32::from(ticked.ram[0x400]) + 256 * u32::from(ticked.ram[0x401]);
            read += ticked.datasette.pulse_index();
            recorded += usize::from(deck == 2) * ticked.datasette.pulse_count();
            ink += ticked
                .framebuffer
                .iter()
                .filter(|&&dot| dot != 0xff00_0000)
                .count();
        }
        assert!(
            interrupts > 1_500 && ink > 300_000 && sounds > 1_000 && frames > 1_300 && capped > 10,
            "too little: {interrupts} interrupts, {ink} dots, {sounds} sound changes, \
             {frames} frames, {capped} cut short"
        );
        assert!(
            read > 5_000 && recorded > 50,
            "too little tape: {read} pulses read, {recorded} recorded"
        );
    }

    fn make_pet() -> Pet {
        let mut kernal = vec![0u8; 0x1000];
        // Reset vector at $FFFC/$FFFD = $F000 — execute NOPs forever.
        kernal[0x0FFC] = 0x00;
        kernal[0x0FFD] = 0xF0;
        for byte in kernal.iter_mut().take(0x0FFC) {
            *byte = 0xEA;
        }
        Pet::new(
            kernal,
            vec![0u8; 0x2000],
            vec![0u8; 0x0800],
            vec![0u8; 0x1000],
            Board::Pet4032,
        )
    }

    /// VIA register addresses on the PET's $E840 block.
    const VIA_SR: u16 = 0xE84A;
    const VIA_ACR: u16 = 0xE84B;
    const VIA_PCR: u16 = 0xE84C;
    const VIA_T2L_L: u16 = 0xE848;

    #[test]
    fn the_shift_register_tone_reaches_the_piezo() {
        // The PET's BASIC tone path: shift register in free-running output mode
        // (ACR bits 4-2 = 100), clocked at the T2 rate, rotating an SR pattern
        // onto CB2. T2 sets the pitch, the SR byte the timbre.
        let mut sys = make_pet();
        sys.mem_write(VIA_T2L_L, 100);
        sys.mem_write(VIA_ACR, 0b0001_0000);
        sys.mem_write(VIA_SR, 0xF0);
        sys.run_frame();

        let audio = sys.take_audio_buffer();
        assert!(!audio.is_empty(), "a frame yields audio samples");
        assert!(
            audio.iter().any(|&s| s > 0.0),
            "piezo-high samples are present"
        );
        assert!(
            audio.iter().any(|&s| s < 0.0),
            "piezo-low samples are present"
        );
    }

    #[test]
    fn a_pcr_driven_cb2_clicks_the_piezo() {
        // CB2 driven straight from the PCR, no shift register: manual-output
        // low (110) then manual-output high (111). Type-in programs click the
        // disc this way.
        let mut sys = make_pet();
        sys.mem_write(VIA_PCR, 0b1100_0000);
        sys.run_frame();
        let low = sys.take_audio_buffer();
        assert!(
            low.iter().all(|&s| s < 0.0),
            "manual-output low holds the piezo down"
        );

        sys.mem_write(VIA_PCR, 0b1110_0000);
        sys.run_frame();
        let high = sys.take_audio_buffer();
        assert!(
            high.iter().all(|&s| s > 0.0),
            "manual-output high holds the piezo up"
        );
    }

    #[test]
    fn a_silent_machine_emits_a_constant_level() {
        let mut sys = make_pet();
        sys.run_frame();
        let audio = sys.take_audio_buffer();
        assert!(!audio.is_empty(), "samples are emitted even when silent");
        assert!(
            audio.iter().all(|&s| (s - audio[0]).abs() < f32::EPSILON),
            "an untouched CB2 produces no waveform"
        );
    }

    const PIA_PORT_A: u16 = 0xE810;
    const PIA_CRA: u16 = 0xE811;
    const PIA_CRB: u16 = 0xE813;
    const VIA_PORT_B: u16 = 0xE840;
    const VIA_DDRB: u16 = 0xE842;
    const MOTOR_ON: u8 = 0x34;
    const MOTOR_OFF: u8 = 0x3C;

    #[test]
    fn a_key_on_the_deck_pulls_pa4_low() {
        let mut sys = make_pet();
        sys.mem_write(PIA_CRA, 0x3C);
        sys.insert_blank_writable_tape();
        assert_eq!(sys.mem_read(PIA_PORT_A), 0xFF);
        sys.datasette_mut().play();
        assert_eq!(sys.mem_read(PIA_PORT_A), 0xEF);
        sys.datasette_mut().stop();
        assert_eq!(sys.mem_read(PIA_PORT_A), 0xFF);
    }

    #[test]
    fn the_motor_runs_while_cb2_is_low_and_each_pulse_pulls_ca1_low() {
        let mut sys = make_pet();
        sys.mem_write(PIA_CRA, 0x3C);
        sys.datasette.load_tap(TapImage {
            version: 1,
            system: TapSystem::Pet,
            video: TapVideo::Pal,
            pulses: vec![100, 300],
        });
        sys.datasette_mut().play();
        sys.mem_write(PIA_CRB, MOTOR_OFF);
        for _ in 0..2 * MOTOR_DELAY_CYCLES {
            sys.tick();
        }
        assert!(!sys.datasette().motor_on());

        sys.mem_write(PIA_CRB, MOTOR_ON);
        for _ in 0..MOTOR_DELAY_CYCLES - 1 {
            sys.tick();
        }
        assert!(!sys.datasette().motor_on());
        let mut edges = Vec::new();
        for cycle in 0..1_000 {
            sys.tick();
            if sys.mem_read(PIA_CRA) & 0x80 != 0 {
                edges.push(cycle);
                sys.mem_read(PIA_PORT_A); // clears the flag
            }
        }
        assert_eq!(edges, [99, 399]);
    }

    #[test]
    fn a_cycle_of_pb3_is_recorded_as_one_pulse() {
        let mut sys = make_pet();
        sys.insert_blank_writable_tape();
        sys.datasette_mut().play();
        sys.mem_write(VIA_DDRB, 0x08);
        sys.mem_write(PIA_CRB, MOTOR_ON);
        for _ in 0..MOTOR_DELAY_CYCLES + 10 {
            sys.tick();
        }
        for half in [100, 100, 200, 200, 50] {
            let level = sys.via.orb() ^ 0x08;
            sys.mem_write(VIA_PORT_B, level);
            for _ in 0..half {
                sys.tick();
            }
        }
        let tape = sys.datasette().recorded_tap_image().expect("writable");
        assert_eq!(tape.pulses, [200, 400]);
        let saved = sys.flush_tape_image().expect("encodes").expect("writable");
        sys.load_tap_bytes(&saved).expect("a PET tape");
        assert_eq!(sys.datasette().pulse_count(), 2);
    }

    #[test]
    fn a_tape_for_another_computer_is_refused() {
        let mut sys = make_pet();
        let mut image = TapImage {
            version: 1,
            system: TapSystem::Vic20,
            video: TapVideo::Pal,
            pulses: vec![48],
        };
        let err = sys.load_tap_bytes(&encode_tap(&image).expect("encodes"));
        assert!(err.expect_err("a VIC-20 tape").contains("Vic20"));
        // Tapes that never said which computer they were for read as the C64's.
        image.system = TapSystem::C64;
        sys.load_tap_bytes(&encode_tap(&image).expect("encodes"))
            .expect("an unmarked tape");
    }

    #[test]
    fn a_frame_yields_close_to_the_declared_sample_rate() {
        let mut sys = make_pet();
        let cycles = sys.run_frame();
        let expected = cycles * AUDIO_SAMPLE_RATE / CPU_CLOCK_HZ;
        let got = sys.take_audio_buffer().len() as u64;
        assert!(
            got.abs_diff(expected) <= 1,
            "{got} samples for {cycles} cycles, expected about {expected}"
        );
    }

    #[test]
    fn the_audio_buffer_drains() {
        let mut sys = make_pet();
        sys.run_frame();
        assert!(!sys.take_audio_buffer().is_empty());
        assert!(
            sys.take_audio_buffer().is_empty(),
            "a second take returns nothing without another frame"
        );
    }

    #[test]
    fn frame_advances_frame_count() {
        let mut pet = make_pet();
        let _ = pet.run_frame();
        assert_eq!(pet.frame_count(), 1);
    }

    #[test]
    fn framebuffer_correct_size_40_col() {
        let pet = make_pet();
        assert_eq!(pet.framebuffer_width(), SCREEN_WIDTH_40);
        assert_eq!(pet.framebuffer_height(), SCREEN_HEIGHT);
        assert_eq!(
            pet.framebuffer().len(),
            (SCREEN_WIDTH_40 * SCREEN_HEIGHT) as usize
        );
    }

    #[test]
    fn framebuffer_correct_size_80_col() {
        let pet = Pet::new(
            vec![0u8; 0x1000],
            vec![0u8; 0x2000],
            vec![0u8; 0x0800],
            vec![0u8; 0x1000],
            Board::Pet8032,
        );
        assert_eq!(pet.framebuffer_width(), SCREEN_WIDTH_80);
    }

    #[test]
    fn ram_round_trips() {
        let mut pet = make_pet();
        pet.mem_write(0x0100, 0x55);
        assert_eq!(pet.mem_read(0x0100), 0x55);
    }

    #[test]
    fn video_ram_round_trips() {
        let mut pet = make_pet();
        pet.mem_write(0x8000, 0xAA);
        assert_eq!(pet.mem_read(0x8000), 0xAA);
    }

    #[test]
    fn rom_writes_ignored() {
        let mut pet = make_pet();
        let before = pet.mem_read(0xF000);
        pet.mem_write(0xF000, 0xFF);
        assert_eq!(pet.mem_read(0xF000), before);
    }

    #[test]
    fn snapshot_round_trips_live_state() {
        let mut pet = make_pet();
        pet.run_frame();
        // PET RAM is $0000-$7FFF; poke a low address and confirm via the read
        // path that it took.
        pet.poke(0x0400, 0x5A);
        assert_eq!(pet.mem_read(0x0400), 0x5A);

        pet.run_frame();
        let first = postcard::to_allocvec(&pet).expect("encode first");
        pet.run_frame();
        let second = postcard::to_allocvec(&pet).expect("encode second");
        assert_ne!(
            first, second,
            "advancing a frame must change the serialised state"
        );

        let restored: Pet = postcard::from_bytes(&first).expect("decode first");
        let reserialised = postcard::to_allocvec(&restored).expect("re-encode restored");
        assert_eq!(
            first, reserialised,
            "restoring then re-serialising must be byte-identical"
        );
    }

    #[test]
    fn frame_matches_the_901498_01_editor_in_vice() {
        let mut pet = make_pet();
        pet.run_frame();
        assert_eq!(pet.run_frame(), 20_000);
    }
    #[test]
    fn paired_fetches_do_not_double_the_crtc_clock() {
        let mut pet = Pet::new(
            vec![0; 4096],
            vec![0; 12288],
            vec![0; 2048],
            vec![0; 2048],
            Board::Pet8032,
        );
        pet.run_frame();
        assert_eq!(pet.run_frame(), 19_992);
    }
}

#[cfg(test)]
mod hardware_tests;
