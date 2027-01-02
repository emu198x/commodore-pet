//! `LOAD` and `SAVE` on the cassette, through the runtime's media slot
//! (emu198x#351).
//!
//! The `#[ignore]`d tests run each board's own unmodified ROMs, from
//! `$EMU198X_PET_ROMS` or `~/.emu198x/roms/commodore-pet/`. The original
//! 2001's are chip dumps in `$EMU198X_PET_ORIGINAL_ROM_DIR`. The KERNAL does
//! all the reading and writing. The tests only type, and press the deck's keys.

use std::path::PathBuf;

use emu198x_runtime_commodore_pet::{
    BASIC_FIRMWARE_ID, CHAR_FIRMWARE_ID, EDITOR_FIRMWARE_ID, KERNAL_FIRMWARE_ID, Model, PetRuntime,
    PetSessionQueryProvider,
};
use emu198x_shell::{
    ControlCommand, FamilyRuntime, FirmwareImage, FirmwareSet, HeadlessSession, MachineCore,
    MachineError, MediaImage, MediaKind, MediaSet, MediaTransportAction, MediaTransportCommand,
    ResetKind,
};
use format198x_commodore_c64_tap::{TapImage, TapSystem, TapVideo, encode_tap, parse_tap};

type Session = HeadlessSession<PetRuntime, PetSessionQueryProvider>;

fn load(runtime: &mut PetRuntime, bytes: &[u8], writable: bool) -> Result<(), MachineError> {
    let mut media = MediaSet::new();
    media.push(MediaImage::new("tape-1", MediaKind::Tape, bytes).writable(writable));
    runtime.load_media(&media)
}

fn key(action: MediaTransportAction) -> ControlCommand {
    ControlCommand::MediaTransport(MediaTransportCommand::new("tape-1", action))
}

/// The three wave lengths of Commodore's tape format, in cycles at 1 MHz.
const SHORT: u32 = 368;
const MEDIUM: u32 = 528;
const LONG: u32 = 704;

/// A program tape written by this test, not by the emulated machine, so
/// that `LOAD` is checked against something other than our own `SAVE`.
///
/// Each block is a leader, a countdown, the data, its checksum and an end
/// mark, and then all of it again with a different countdown. A byte is a
/// long-medium mark, eight bits with the lowest first, and odd parity.
fn program_tape(name: &[u8], start: u16, program: &[u8]) -> Vec<u8> {
    let byte = |pulses: &mut Vec<u32>, value: u8| {
        pulses.extend([LONG, MEDIUM]);
        let parity = value.count_ones().is_multiple_of(2);
        for bit in (0..8).map(|bit| value >> bit & 1 != 0).chain([parity]) {
            pulses.extend(if bit {
                [MEDIUM, SHORT]
            } else {
                [SHORT, MEDIUM]
            });
        }
    };
    let block = |pulses: &mut Vec<u32>, leader: usize, data: &[u8]| {
        for (leader, countdown) in [(leader, 0x80), (80, 0)] {
            pulses.extend(vec![SHORT; leader]);
            for count in (1..=9).rev() {
                byte(pulses, countdown | count);
            }
            for &value in data {
                byte(pulses, value);
            }
            byte(pulses, data.iter().fold(0, |sum, value| sum ^ value));
            pulses.extend([LONG, SHORT]);
        }
        pulses.extend([SHORT; 80]);
    };
    let end = start + u16::try_from(program.len()).expect("short program");
    let mut header = vec![1];
    header.extend(start.to_le_bytes());
    header.extend(end.to_le_bytes());
    header.extend(name);
    header.resize(192, b' ');
    let mut pulses = Vec::new();
    block(&mut pulses, 6_000, &header);
    block(&mut pulses, 5_000, program);
    encode_tap(&TapImage {
        version: 1,
        system: TapSystem::Pet,
        video: TapVideo::Pal,
        pulses,
    })
    .expect("encodes")
}

/// `10 PRINT"TAPE"+"WORKS"`. Only running it shows the two words joined.
const PROGRAM: &[u8] = b"\x15\x04\x0A\x00\x99\"TAPE\"\xAA\"WORKS\"\x00\x00\x00";

fn synthetic() -> PetRuntime {
    let mut kernal = vec![0xEA; 4096];
    kernal[0x0FFC..0x0FFE].copy_from_slice(&[0x00, 0xF0]);
    PetRuntime::new(
        Model::Pet40Col,
        kernal,
        vec![0; 12288],
        vec![0; 2048],
        vec![0; 2048],
    )
    .expect("ROM sizes")
}

#[test]
fn the_deck_has_keys_and_can_be_emptied() {
    let mut runtime = synthetic();
    load(&mut runtime, &[], true).expect("blank tape");
    let pressed = |runtime: &PetRuntime| {
        runtime
            .machine()
            .expect("machine")
            .datasette()
            .sense_active()
    };
    runtime
        .command(&key(MediaTransportAction::Start))
        .expect("PLAY");
    assert!(pressed(&runtime));
    runtime
        .command(&key(MediaTransportAction::Stop))
        .expect("STOP");
    assert!(!pressed(&runtime));
    assert!(runtime.flush_tape_image().expect("encodes").is_some());
    runtime.eject_media("tape-1").expect("ejects");
    assert_eq!(runtime.flush_tape_image().expect("encodes"), None);
}

#[test]
fn a_tape_stays_in_through_a_reset_and_a_saved_state() {
    let mut runtime = synthetic();
    load(&mut runtime, &program_tape(b"T", 0x0401, PROGRAM), false).expect("tape");
    let machine = runtime.machine_mut().expect("machine");
    machine.datasette_mut().play();
    machine.poke(0xE813, 0x34); // the motor
    let mut session = HeadlessSession::new(runtime, 20_000);
    session.run_frames(10).expect("runs");
    let read = |runtime: &PetRuntime| {
        runtime
            .machine()
            .expect("machine")
            .datasette()
            .pulse_index()
    };
    assert!(read(session.machine()) > 100);

    let saved = session.machine().snapshot().expect("saves");
    let mut restored = synthetic();
    restored.restore(&saved).expect("restores");
    let mut restored = HeadlessSession::new(restored, 20_000);
    session.run_frames(3).expect("runs on");
    restored.run_frames(3).expect("runs on");
    assert_eq!(
        restored.machine().snapshot().expect("restored"),
        session.machine().snapshot().expect("original")
    );

    let before = read(session.machine());
    session.machine_mut().reset(ResetKind::Hard);
    assert_eq!(read(session.machine()), before);
}

#[test]
fn a_tape_stays_in_when_the_model_changes() {
    let mut runtime = synthetic();
    load(&mut runtime, &program_tape(b"T", 0x0401, PROGRAM), false).expect("tape");
    let pulses = |runtime: &PetRuntime| {
        runtime
            .machine()
            .expect("machine")
            .datasette()
            .pulse_count()
    };
    let (kernal, basic, small) = (vec![0xEA; 4096], vec![0; 12288], vec![0; 2048]);
    let mut firmware = FirmwareSet::new();
    for (id, bytes) in [
        (KERNAL_FIRMWARE_ID, &kernal),
        (BASIC_FIRMWARE_ID, &basic),
        (EDITOR_FIRMWARE_ID, &small),
        (CHAR_FIRMWARE_ID, &small),
    ] {
        firmware.push(FirmwareImage::new(id, bytes));
    }
    let wide = runtime
        .replacement(Model::Pet80Col, &firmware)
        .expect("80-column PET");
    assert_ne!(pulses(&wide), 0);
    assert_eq!(pulses(&wide), pulses(&runtime));
}

#[test]
fn a_tape_with_something_on_it_cannot_be_recorded_over() {
    let mut runtime = synthetic();
    let tape = program_tape(b"T", 0x0401, PROGRAM);
    assert!(matches!(
        load(&mut runtime, &tape, true),
        Err(MachineError::InvalidMedia { .. })
    ));
}

#[test]
fn only_a_finished_recording_can_be_exported() {
    let mut runtime = synthetic();
    let refused = |runtime: &PetRuntime, reason: &str| {
        let err = runtime.export_media("tape-1", "tap").expect_err(reason);
        assert!(err.to_string().contains(reason), "{err}");
    };
    refused(&runtime, "no cassette recording");
    load(&mut runtime, &program_tape(b"T", 0x0401, PROGRAM), false).expect("tape");
    refused(&runtime, "no cassette recording");
    load(&mut runtime, &[], true).expect("blank tape");
    refused(&runtime, "no cassette recording");

    let machine = runtime.machine_mut().expect("machine");
    machine.datasette_mut().play();
    machine.poke(0xE813, 0x34); // the motor
    machine.poke(0xE842, 0x08);
    for _ in 0..3 {
        machine.run_frame();
    }
    for level in [0x00, 0x08, 0x00, 0x08, 0x00] {
        machine.poke(0xE840, level);
        machine.run_frame();
    }
    refused(&runtime, "still running");
    runtime
        .command(&key(MediaTransportAction::Stop))
        .expect("STOP");
    let tape = runtime.export_media("tape-1", "tap").expect("a recording");
    assert_eq!(parse_tap(&tape).expect("TAP").pulses.len(), 1);
    assert!(runtime.export_media("tape-1", "wav").is_err());
}

fn rom(name: &str) -> Vec<u8> {
    let root = std::env::var_os("EMU198X_PET_ROMS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").expect("HOME"))
                .join(".emu198x/roms/commodore-pet")
        },
        PathBuf::from,
    );
    let path = root.join(name);
    std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// The original 2001's ROMs, one file for each 2 KB chip.
fn original_rom(names: &[&str]) -> Vec<u8> {
    let root = PathBuf::from(
        std::env::var_os("EMU198X_PET_ORIGINAL_ROM_DIR").expect("original ROM directory"),
    );
    names
        .iter()
        .flat_map(|name| std::fs::read(root.join(name)).expect("original ROM"))
        .collect()
}

fn booted(model: Model) -> Session {
    let (kernal, basic, editor, chars) = match model {
        Model::Pet2001Original8k => (
            original_rom(&["901447-06.h4", "901447-07.h7"]),
            original_rom(&[
                "901447-09.h1",
                "901447-02.h5",
                "901447-03.h2",
                "901447-04.h6",
            ]),
            original_rom(&["901447-05.h3"]),
            original_rom(&["901447-08.a2"]),
        ),
        Model::Pet2001n32k => (
            rom("kernal-2.901465-03.bin"),
            rom("basic-2.901465-01-02.bin"),
            rom("edit-2-n.901447-24.bin"),
            rom("characters-2.901447-10.bin"),
        ),
        Model::Pet40Col | Model::Pet80Col => (
            rom("kernal-4.901465-22.bin"),
            rom("basic-4.901465-23-20-21.bin"),
            rom(if model == Model::Pet80Col {
                "edit-4-80-b-50Hz.901474-04.bin"
            } else {
                "edit-4-40-n-50Hz.901498-01.bin"
            }),
            rom("characters-2.901447-10.bin"),
        ),
    };
    let runtime = PetRuntime::new(model, kernal, basic, editor, chars).expect("ROMs");
    let mut session = HeadlessSession::new_with_query_provider(
        runtime,
        model.frame_ticks(),
        PetSessionQueryProvider,
    );
    wait_for(&mut session, "READY.", 300);
    session
}

fn peek(session: &Session, addr: u16) -> u8 {
    session.machine().machine().expect("machine").peek(addr)
}

/// The screen as text, for the letters, digits and punctuation BASIC prints.
fn screen(session: &Session) -> String {
    let cells = session.machine().model().screen_chars() as u16 * 25;
    (0..cells)
        .map(|cell| match peek(session, 0x8000 + cell) & 0x7F {
            code @ 1..=26 => char::from(code + 64),
            code @ 32..=63 => char::from(code),
            _ => ' ',
        })
        .collect()
}

fn wait_for(session: &mut Session, text: &str, frames: u32) {
    for _ in 0..frames {
        if screen(session).contains(text) {
            return;
        }
        session.run_frames(1).expect("runs");
    }
    panic!("no {text:?} in {frames} frames: {:?}", screen(session));
}

/// Type through the KERNAL's ten-character keyboard buffer.
fn type_text(session: &mut Session, text: &str) {
    let (buffer, count) = match session.machine().model() {
        Model::Pet2001Original8k => (0x020Fu16, 0x020D),
        _ => (0x026F, 0x009E),
    };
    for part in text.as_bytes().chunks(10) {
        let machine = session.machine_mut().machine_mut().expect("machine");
        for (at, &byte) in (buffer..).zip(part) {
            machine.poke(at, byte);
        }
        machine.poke(count, u8::try_from(part.len()).expect("at most ten"));
        session.run_frames(20).expect("types");
    }
}

/// `LOAD` the tape in the deck, check it byte for byte, and `RUN` it.
fn load_and_run(model: Model, tape: &[u8], name: &str) {
    let mut session = booted(model);
    load(session.machine_mut(), tape, false).expect("tape");
    type_text(&mut session, "LOAD\r");
    wait_for(&mut session, "PRESS PLAY ON TAPE", 60);
    assert_eq!(
        session
            .machine()
            .machine()
            .expect("machine")
            .datasette()
            .pulse_index(),
        0,
        "the tape waits for its key"
    );
    session
        .command(&key(MediaTransportAction::Start))
        .expect("PLAY");
    wait_for(&mut session, &format!("FOUND {name}"), 3_000);
    wait_for(&mut session, "LOADING", 60);
    for _ in 0..3_000 {
        session.run_frames(1).expect("loads");
        let text = screen(&session);
        if text
            .split("LOADING")
            .nth(1)
            .is_some_and(|after| after.contains("READY."))
        {
            break;
        }
    }
    assert!(
        !screen(&session).contains("ERROR"),
        "{:?}",
        screen(&session)
    );
    let loaded: Vec<u8> = (0x0401..)
        .take(PROGRAM.len())
        .map(|addr| peek(&session, addr))
        .collect();
    assert_eq!(loaded, PROGRAM);
    type_text(&mut session, "RUN\r");
    wait_for(&mut session, "TAPEWORKS", 120);
}

fn save_and_load(model: Model) {
    let mut session = booted(model);
    type_text(&mut session, "10 PRINT\"TAPE\"+\"WORKS\"\r");
    load(session.machine_mut(), &[], true).expect("blank tape");
    type_text(&mut session, "SAVE\"KEPT\"\r");
    wait_for(&mut session, "PRESS PLAY & RECORD ON TAPE", 60);
    session
        .command(&key(MediaTransportAction::Start))
        .expect("RECORD and PLAY");
    wait_for(&mut session, "WRITING KEPT", 60);
    for _ in 0..3_000 {
        session.run_frames(1).expect("records");
        let text = screen(&session);
        if text
            .split("WRITING KEPT")
            .nth(1)
            .is_some_and(|after| after.contains("READY."))
        {
            break;
        }
    }
    session.run_frames(5).expect("the motor stops");
    let tape = session
        .machine()
        .export_media("tape-1", "tap")
        .expect("a recording");
    load_and_run(model, &tape, "KEPT");
}

macro_rules! on_each_board {
    ($($name:ident: $model:ident, $needs:literal;)*) => {
        $(mod $name {
            use super::*;
            #[test]
            #[ignore = $needs]
            fn loads_a_tape_made_elsewhere() {
                let tape = program_tape(b"MADE", 0x0401, PROGRAM);
                load_and_run(Model::$model, &tape, "MADE");
            }
            #[test]
            #[ignore = $needs]
            fn loads_back_what_it_saved() {
                save_and_load(Model::$model);
            }
        })*
    };
}

on_each_board! {
    basic_1_original_2001: Pet2001Original8k,
        "FIXTURE: original 2001 ROM sockets at EMU198X_PET_ORIGINAL_ROM_DIR";
    basic_2_2001n: Pet2001n32k, "FIXTURE: needs PET ROMs — run with --ignored";
    basic_4_4032: Pet40Col, "FIXTURE: needs PET ROMs — run with --ignored";
    basic_4_8032: Pet80Col, "FIXTURE: needs PET ROMs — run with --ignored";
}
