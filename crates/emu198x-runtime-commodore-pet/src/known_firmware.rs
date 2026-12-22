//! The published dumps of the PET firmware, by chip, size and SHA-1.
//!
//! The names and checksums are those of MAME's PET sets. `emu198x-shell` finds
//! a chip by them whatever its file is called, on its own or in a set's zip.

use emu198x_shell::{DumpPart, KnownFirmware};

use crate::profiles::{
    BASIC_FIRMWARE_ID, CHAR_FIRMWARE_ID, EDITOR_FIRMWARE_ID, KERNAL_FIRMWARE_ID, Model,
};

const CHARACTERS_2: DumpPart = DumpPart::whole(
    "901447-10",
    0x800,
    "0157a2d55b7ac4eaeb38475889ebeea52e2593db",
);
const KERNAL_4: DumpPart = DumpPart::whole(
    "901465-22",
    0x1000,
    "96a0fa56e0c937da92971d9c99d504e44e898806",
);
const BASIC_4_23: DumpPart = DumpPart::whole(
    "901465-23",
    0x1000,
    "975ee25e28ff302879424587e5fb4ba19f403adc",
);
const BASIC_4_19: DumpPart = DumpPart::whole(
    "901465-19",
    0x1000,
    "bc2b7c99495fea3eda950ee9e3d6cabe448a452b",
);
const BASIC_4_20: DumpPart = DumpPart::whole(
    "901465-20",
    0x1000,
    "242f98298931d21eaacb55fe635e44b7fc192b0a",
);
const BASIC_4_21: DumpPart = DumpPart::whole(
    "901465-21",
    0x1000,
    "1bb236c72c726e8fb029c68f9bfa5ee803faf0a8",
);

/// BASIC 1: the revised first chip, then the original.
const BASIC_1: &[KnownFirmware] = &[
    KnownFirmware::new(
        KERNAL_FIRMWARE_ID,
        &[
            DumpPart::whole(
                "901447-06.h4",
                0x800,
                "960717282878e7de893d87242ddf9d1512be162e",
            ),
            DumpPart::whole(
                "901447-07.h7",
                0x800,
                "d440f2510bc52e20c3d6bc8b9ded9cea7f462a9c",
            ),
        ],
    ),
    KnownFirmware::new(
        BASIC_FIRMWARE_ID,
        &[
            DumpPart::whole(
                "901447-09.h1",
                0x800,
                "1330580c0614d3556a389da4649488ba04a60908",
            ),
            DumpPart::whole(
                "901447-02.h5",
                0x800,
                "70c0f4fa67a70995b168668c957c3fcf2c8641bd",
            ),
            DumpPart::whole(
                "901447-03.h2",
                0x800,
                "4bf2c20c51a63d213886957485ebef336bb803d0",
            ),
            DumpPart::whole(
                "901447-04.h6",
                0x800,
                "d293972d529023d8fd1f493149e4777b5c253a69",
            ),
        ],
    ),
    KnownFirmware::new(
        BASIC_FIRMWARE_ID,
        &[
            DumpPart::whole(
                "901447-01.h1",
                0x800,
                "831db40324113ee996c434d38b4add3fd1f820bd",
            ),
            DumpPart::whole(
                "901447-02.h5",
                0x800,
                "70c0f4fa67a70995b168668c957c3fcf2c8641bd",
            ),
            DumpPart::whole(
                "901447-03.h2",
                0x800,
                "4bf2c20c51a63d213886957485ebef336bb803d0",
            ),
            DumpPart::whole(
                "901447-04.h6",
                0x800,
                "d293972d529023d8fd1f493149e4777b5c253a69",
            ),
        ],
    ),
    KnownFirmware::new(
        EDITOR_FIRMWARE_ID,
        &[DumpPart::whole(
            "901447-05.h3",
            0x800,
            "f02f5fb492ba93dbbd390f24c10f7a832dec432a",
        )],
    ),
    KnownFirmware::new(
        CHAR_FIRMWARE_ID,
        &[DumpPart::whole(
            "901447-08.a2",
            0x800,
            "3e067cc621e4beafca2b90cb8f6dba975df2855b",
        )],
    ),
];

const BASIC_2: &[KnownFirmware] = &[
    KnownFirmware::new(
        KERNAL_FIRMWARE_ID,
        &[DumpPart::whole(
            "901465-03.ud9",
            0x1000,
            "38742bdf449f629bcba6276ef24d3daeb7da6e84",
        )],
    ),
    KnownFirmware::new(
        BASIC_FIRMWARE_ID,
        &[
            DumpPart::whole(
                "901465-01.ud6",
                0x1000,
                "3622111f486d0e137022523657394befa92bde44",
            ),
            DumpPart::whole(
                "901465-02.ud7",
                0x1000,
                "1bc0ebf27c9bb62ad71bca40313e874234cab6ac",
            ),
        ],
    ),
    KnownFirmware::new(
        EDITOR_FIRMWARE_ID,
        &[DumpPart::whole(
            "901447-24.ud8",
            0x800,
            "5e5502ce32f5a7e387d65efe058916282041e54b",
        )],
    ),
    KnownFirmware::new(CHAR_FIRMWARE_ID, &[CHARACTERS_2]),
];

/// The 50 Hz editors, which are the ones these boards' timing needs.
const COLUMNS_40: &[KnownFirmware] = &[
    KnownFirmware::new(KERNAL_FIRMWARE_ID, &[KERNAL_4]),
    KnownFirmware::new(BASIC_FIRMWARE_ID, &[BASIC_4_23, BASIC_4_20, BASIC_4_21]),
    KnownFirmware::new(BASIC_FIRMWARE_ID, &[BASIC_4_19, BASIC_4_20, BASIC_4_21]),
    KnownFirmware::new(
        EDITOR_FIRMWARE_ID,
        &[DumpPart::whole(
            "901498-01.ud7",
            0x800,
            "05af284c914d53a52987b5f602466de75765f650",
        )],
    ),
    KnownFirmware::new(CHAR_FIRMWARE_ID, &[CHARACTERS_2]),
];
const COLUMNS_80: &[KnownFirmware] = &[
    KnownFirmware::new(KERNAL_FIRMWARE_ID, &[KERNAL_4]),
    KnownFirmware::new(BASIC_FIRMWARE_ID, &[BASIC_4_23, BASIC_4_20, BASIC_4_21]),
    KnownFirmware::new(BASIC_FIRMWARE_ID, &[BASIC_4_19, BASIC_4_20, BASIC_4_21]),
    KnownFirmware::new(
        EDITOR_FIRMWARE_ID,
        &[DumpPart::whole(
            "901474-04.ud7",
            0x800,
            "66887061b6c4ebef7d6efb90af9afd5e2c3b08ba",
        )],
    ),
    KnownFirmware::new(CHAR_FIRMWARE_ID, &[CHARACTERS_2]),
];

pub(crate) const fn known_firmware(model: Model) -> &'static [KnownFirmware] {
    match model {
        Model::Pet2001n32k => BASIC_2,
        Model::Pet40Col => COLUMNS_40,
        Model::Pet80Col => COLUMNS_80,
        Model::Pet2001Original8k => BASIC_1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dump_is_for_an_image_its_model_takes() {
        for model in Model::ALL {
            let sources = model.firmware_sources();
            for entry in known_firmware(model) {
                assert!(
                    sources.iter().any(|source| source.id == entry.id),
                    "{model:?}: {}",
                    entry.id
                );
                assert_eq!(
                    entry.image_size(),
                    match entry.id {
                        KERNAL_FIRMWARE_ID => 0x1000,
                        BASIC_FIRMWARE_ID => match model {
                            Model::Pet40Col | Model::Pet80Col => 0x3000,
                            _ => 0x2000,
                        },
                        _ => 0x800,
                    },
                    "{model:?}: {}",
                    entry.id
                );
                for part in entry.parts {
                    assert!(part.offset + part.length <= part.size, "{}", part.chip);
                    assert_eq!(part.sha1.len(), 40, "{}", part.chip);
                }
            }
        }
    }
}
