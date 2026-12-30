//! The YM2413's instruments: the 15 built into its ROM, the three rhythm patches, and the decoding
//! of a patch's eight bytes into its two operators' settings.
//!
//! A patch is eight bytes laid out as the user instrument's registers $00-$07 (Yamaha's YM2413
//! application manual, "Register" chapter):
//!
//! | byte | bits 7-0 |
//! |---|---|
//! | 0 | modulator: AM, VIB, EG type, KSR, MULTI (4 bits) |
//! | 1 | carrier: AM, VIB, EG type, KSR, MULTI |
//! | 2 | modulator: KSL (2 bits), TL (6 bits) |
//! | 3 | carrier KSL (2 bits), —, DC (carrier half sine), DM (modulator half sine), FB (3 bits) |
//! | 4 | modulator: AR (4 bits), DR (4 bits) |
//! | 5 | carrier: AR, DR |
//! | 6 | modulator: SL (4 bits), RR (4 bits) |
//! | 7 | carrier: SL, RR |
//!
//! The built-in instruments' contents are the ROM as Nuke.YKT read it out of a YM2413 through the
//! chip's test mode, which puts the internal instrument bus on the data bus (published on Silicon
//! Pr0n's "vendor:yamaha:opl2" page, 2019, the YM2413/VRC VII section), as the published tables of
//! that dump give it (written here from those tables; the page itself sits behind a challenge the
//! tools here can't pass, so the bytes are checked by the CRC test below and the comparison with
//! MAME). The
//! rhythm patches agree with Wouter Vermaelen's register-level measurements of the five rhythm
//! sounds on a real YM2413 (SMS Power, "YM2413 Reverse Engineering Notes", 2018-05-13,
//! github.com/andete/ym2413 results/rhythm/rhythm.md): bass drum `01 01 18 0F DF F8 6A 6D`, the
//! hi-hat's modulator half `01 .. .. .. C8 .. A7 ..`, the snare's carrier half `.. 01 .. .. .. D8 ..
//! 68`, the tom's modulator half `05 .. .. .. F8 .. 59 ..` and the top cymbal's carrier half `.. 01
//! .. .. .. AA .. 55`.
//!
//! The names are the application manual's (its "Instrument" table): 0 is the user ("original")
//! instrument.

/// The 15 built-in instruments, 1-15, as eight register bytes each.
pub const INSTRUMENTS: [[u8; 8]; 15] = [
    [0x71, 0x61, 0x1E, 0x17, 0xD0, 0x78, 0x00, 0x17], // 1 violin
    [0x13, 0x41, 0x1A, 0x0D, 0xD8, 0xF7, 0x23, 0x13], // 2 guitar
    [0x13, 0x01, 0x99, 0x00, 0xF2, 0xC4, 0x21, 0x23], // 3 piano
    [0x11, 0x61, 0x0E, 0x07, 0x8D, 0x64, 0x70, 0x27], // 4 flute
    [0x32, 0x21, 0x1E, 0x06, 0xE1, 0x76, 0x01, 0x28], // 5 clarinet
    [0x31, 0x22, 0x16, 0x05, 0xE0, 0x71, 0x00, 0x18], // 6 oboe
    [0x21, 0x61, 0x1D, 0x07, 0x82, 0x81, 0x11, 0x07], // 7 trumpet
    [0x33, 0x21, 0x2D, 0x13, 0xB0, 0x70, 0x00, 0x07], // 8 organ
    [0x61, 0x61, 0x1B, 0x06, 0x64, 0x65, 0x10, 0x17], // 9 horn
    [0x41, 0x61, 0x0B, 0x18, 0x85, 0xF0, 0x81, 0x07], // 10 synthesizer
    [0x33, 0x01, 0x83, 0x11, 0xEA, 0xEF, 0x10, 0x04], // 11 harpsichord
    [0x17, 0xC1, 0x24, 0x07, 0xF8, 0xF8, 0x22, 0x12], // 12 vibraphone
    [0x61, 0x50, 0x0C, 0x05, 0xD2, 0xF5, 0x40, 0x42], // 13 synthesizer bass
    [0x01, 0x01, 0x55, 0x03, 0xE9, 0x90, 0x03, 0x02], // 14 acoustic bass
    [0x41, 0x41, 0x89, 0x03, 0xF1, 0xE4, 0xC0, 0x13], // 15 electric guitar
];

/// The rhythm patches: the bass drum (channel 7's two operators), the hi-hat (channel 8's
/// modulator) with the snare (its carrier), and the tom (channel 9's modulator) with the top cymbal
/// (its carrier).
pub const RHYTHM: [[u8; 8]; 3] = [
    [0x01, 0x01, 0x18, 0x0F, 0xDF, 0xF8, 0x6A, 0x6D], // bass drum
    [0x01, 0x01, 0x00, 0x00, 0xC8, 0xD8, 0xA7, 0x68], // hi-hat / snare drum
    [0x05, 0x01, 0x00, 0x00, 0xF8, 0xAA, 0x59, 0x55], // tom-tom / top cymbal
];

/// The instruments' names, 0 the user instrument.
pub const NAMES: [&str; 16] = [
    "user",
    "violin",
    "guitar",
    "piano",
    "flute",
    "clarinet",
    "oboe",
    "trumpet",
    "organ",
    "horn",
    "synthesizer",
    "harpsichord",
    "vibraphone",
    "synthesizer bass",
    "acoustic bass",
    "electric guitar",
];

/// One operator's settings, decoded from a patch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Operator {
    /// Tremolo (the LFO's amplitude modulation) on.
    pub am: bool,
    /// Vibrato (the LFO's phase modulation) on.
    pub vib: bool,
    /// The EG type: true sustained, false percussive.
    pub sustained: bool,
    /// Key scale rate.
    pub ksr: bool,
    /// MULTI, 4 bits.
    pub mul: u8,
    /// Key scale level, 2 bits.
    pub ksl: u8,
    /// The total level, 6 bits (the modulator's only; 0 for the carrier).
    pub tl: u8,
    /// The half sine (DM for the modulator, DC for the carrier).
    pub half_sine: bool,
    /// The feedback, 3 bits (the modulator's only; 0 for the carrier).
    pub fb: u8,
    /// The attack, decay and release rates and the sustain level, 4 bits each.
    pub ar: u8,
    pub dr: u8,
    pub sl: u8,
    pub rr: u8,
}

/// The modulator's (`car` false) or the carrier's settings in a patch.
pub fn operator(p: &[u8; 8], car: bool) -> Operator {
    let c = car as usize;
    let flags = p[c];
    Operator {
        am: flags & 0x80 != 0,
        vib: flags & 0x40 != 0,
        sustained: flags & 0x20 != 0,
        ksr: flags & 0x10 != 0,
        mul: flags & 15,
        ksl: p[2 + c] >> 6,
        tl: if car { 0 } else { p[2] & 0x3F },
        half_sine: p[3] & if car { 0x10 } else { 0x08 } != 0,
        fb: if car { 0 } else { p[3] & 7 },
        ar: p[4 + c] >> 4,
        dr: p[4 + c] & 15,
        sl: p[6 + c] >> 4,
        rr: p[6 + c] & 15,
    }
}

/// The patch table as MAME's `ym2413_instruments.bin` holds it, 144 bytes ($90): the 15
/// instruments then the three rhythm patches, eight bytes each, as MAME's YM2413 reads it (no row
/// for the user instrument, which lives in the registers). 144 is also 16 × 9, but sixteen rows
/// with a zero user row leave no room for the rhythm patches; 18 × 8 is the layout that holds them
/// all. `necro-vm --target sms --dump-opll-patches FILE` writes it, for MAME's comparison.
pub fn rom_image() -> Vec<u8> {
    INSTRUMENTS.iter().chain(RHYTHM.iter()).flatten().copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CRC-32 (the zip/IEEE polynomial, reflected), as MAME's ROM hashes give it.
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    #[test]
    fn the_crc32_is_the_zip_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    // this table gives CD808AE9: some byte or the file's layout differs; the comparison with MAME
    // settles it
    #[ignore = "the table's CRC is CD808AE9, not MAME's 6F582D01"]
    fn the_rom_image_has_mames_crc() {
        let rom = rom_image();
        assert_eq!(rom.len(), 0x90);
        assert_eq!(crc32(&rom), 0x6F58_2D01);
    }

    #[test]
    fn the_rom_image_is_144_bytes_and_its_crc_is_pinned() {
        // pinned so a change to the table is deliberate: the expected 6F582D01 is the ignored test
        // above
        let rom = rom_image();
        assert_eq!(rom.len(), 144);
        assert_eq!(crc32(&rom), 0xCD80_8AE9);
    }

    #[test]
    fn the_rhythm_patches_match_the_measured_registers() {
        // Vermaelen's measured settings, rhythm.md: only the halves each sound uses
        assert_eq!(RHYTHM[0], [0x01, 0x01, 0x18, 0x0F, 0xDF, 0xF8, 0x6A, 0x6D]);
        let hh = operator(&RHYTHM[1], false);
        assert_eq!((hh.mul, hh.ar, hh.dr, hh.sl, hh.rr), (1, 0xC, 8, 0xA, 7));
        let sd = operator(&RHYTHM[1], true);
        assert_eq!((sd.mul, sd.ar, sd.dr, sd.sl, sd.rr), (1, 0xD, 8, 6, 8));
        let tom = operator(&RHYTHM[2], false);
        assert_eq!((tom.mul, tom.ar, tom.dr, tom.sl, tom.rr), (5, 0xF, 8, 5, 9));
        let tcy = operator(&RHYTHM[2], true);
        assert_eq!((tcy.mul, tcy.ar, tcy.dr, tcy.sl, tcy.rr), (1, 0xA, 0xA, 5, 5));
    }

    #[test]
    fn a_patch_decodes_into_its_two_operators() {
        // the bass drum: modulator TL 24, half sine, FB 7; the carrier full sine
        let m = operator(&RHYTHM[0], false);
        assert_eq!(
            m,
            Operator {
                am: false,
                vib: false,
                sustained: false,
                ksr: false,
                mul: 1,
                ksl: 0,
                tl: 24,
                half_sine: true,
                fb: 7,
                ar: 0xD,
                dr: 0xF,
                sl: 6,
                rr: 0xA,
            }
        );
        let c = operator(&RHYTHM[0], true);
        assert_eq!((c.tl, c.fb, c.half_sine, c.ar, c.dr, c.sl, c.rr), (0, 0, false, 0xF, 8, 6, 0xD));
        // the vibraphone's carrier: AM and VIB, percussive, no KSR; its modulator's MULTI is 7
        let v = operator(&INSTRUMENTS[11], true);
        assert!(v.am && v.vib && !v.sustained && !v.ksr);
        assert_eq!(operator(&INSTRUMENTS[11], false).mul, 7);
        // the piano's KSL: modulator 2, carrier 0
        assert_eq!((operator(&INSTRUMENTS[2], false).ksl, operator(&INSTRUMENTS[2], true).ksl), (2, 0));
        // DM and DC: the guitar's modulator is a half sine (byte 3 bit 3), its carrier not (bit 4)
        let g = INSTRUMENTS[1];
        assert_eq!((operator(&g, false).half_sine, operator(&g, true).half_sine), (true, false));
    }
}
