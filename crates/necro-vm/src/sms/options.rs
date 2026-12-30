//! Which machine runs: the model, the video standard, the region and the FM sound unit.
//!
//! The defaults come from the cartridge's "TMR SEGA" header, at $7FF0, $3FF0 or $1FF0 (SMS
//! Power's ROM header page: the last two for small ROMs, $7FF0 the only one known software uses;
//! the first one found in that order is taken), whose last byte's high nibble is the region code that necroassembler's `.cartridge_region`
//! writes (SMS Power's ROM header notes):
//!
//! | Code | Model | Region | FM |
//! |---|---|---|---|
//! | 3 (SMS Japan) | `sms1` | `japan` | on: the Japanese Master System has the unit built in |
//! | 4 (SMS export) | `sms2` | `export` | off |
//! | 5 (GG Japan) | `gg` | `japan` | off |
//! | 6, 7 (GG export, international) | `gg` | `export` | off |
//!
//! Any other code, or no header, is `sms2` `export`; the video is always `ntsc` (the header
//! doesn't say). The Game Gear has one timing everywhere (NTSC's) and no FM unit: `check` refuses
//! PAL or FM on it.

/// The console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// The Master System (VDP 315-5124), as the Mark III and the Japanese Master System.
    Sms1,
    /// The Master System II (VDP 315-5246).
    Sms2,
    /// The Game Gear (VDP 315-5378).
    Gg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Video {
    Ntsc,
    Pal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Export,
    Japan,
}

/// The machine a ROM runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub model: Model,
    pub video: Video,
    pub region: Region,
    /// The YM2413 FM sound unit (ports $F0-$F2).
    pub fm: bool,
}

impl Default for Options {
    /// A Master System II, export, NTSC, no FM: what a ROM without a header runs on.
    fn default() -> Options {
        Options { model: Model::Sms2, video: Video::Ntsc, region: Region::Export, fm: false }
    }
}

/// Where the "TMR SEGA" header is: necroassembler's `.cartridge` writes it here (a ROM of 32 KB or
/// more).
pub const HEADER: usize = 0x7FF0;

/// Where a "TMR SEGA" header may be, in the order they are looked at: $7FF0, then the 16 KB and
/// 8 KB ROMs' $3FF0 and $1FF0.
pub const HEADERS: [usize; 3] = [HEADER, 0x3FF0, 0x1FF0];

impl Model {
    pub const ALL: [Model; 3] = [Model::Sms1, Model::Sms2, Model::Gg];

    pub fn name(self) -> &'static str {
        match self {
            Model::Sms1 => "sms1",
            Model::Sms2 => "sms2",
            Model::Gg => "gg",
        }
    }

    pub fn parse(s: &str) -> Result<Model, String> {
        Model::ALL.into_iter().find(|m| m.name() == s).ok_or_else(|| format!("unknown model '{s}': sms1, sms2 or gg"))
    }
}

impl Video {
    pub fn name(self) -> &'static str {
        match self {
            Video::Ntsc => "ntsc",
            Video::Pal => "pal",
        }
    }

    pub fn parse(s: &str) -> Result<Video, String> {
        match s {
            "ntsc" => Ok(Video::Ntsc),
            "pal" => Ok(Video::Pal),
            _ => Err(format!("unknown video '{s}': ntsc or pal")),
        }
    }
}

impl Region {
    pub fn name(self) -> &'static str {
        match self {
            Region::Export => "export",
            Region::Japan => "japan",
        }
    }

    pub fn parse(s: &str) -> Result<Region, String> {
        match s {
            "export" => Ok(Region::Export),
            "japan" => Ok(Region::Japan),
            _ => Err(format!("unknown region '{s}': export or japan")),
        }
    }
}

impl Options {
    /// The defaults for `rom`, from its header's region code (see the module doc).
    pub fn from_header(rom: &[u8]) -> Options {
        let header = HEADERS.iter().find_map(|&at| rom.get(at..at + 16).filter(|h| &h[..8] == b"TMR SEGA"));
        let Some(h) = header else { return Options::default() };
        let code = h[15] >> 4;
        let (model, region) = match code {
            3 => (Model::Sms1, Region::Japan),
            5 => (Model::Gg, Region::Japan),
            6 | 7 => (Model::Gg, Region::Export),
            _ => (Model::Sms2, Region::Export),
        };
        Options { model, video: Video::Ntsc, region, fm: code == 3 }
    }

    /// These options (the header's, as `from_header` gives them) with the ones the user chose over
    /// them; each one left out (`None`) stays the header's, except that a Game Gear takes NTSC and
    /// no FM unit when the video or the FM is left out, whatever the header says (a Japanese
    /// Master System header asks for the FM unit). A Game Gear with PAL or FM chosen is still
    /// refused by `check`.
    pub fn with_overrides(
        self,
        model: Option<Model>,
        video: Option<Video>,
        region: Option<Region>,
        fm: Option<bool>,
    ) -> Options {
        let model = model.unwrap_or(self.model);
        let gg = model == Model::Gg;
        Options {
            model,
            video: video.unwrap_or(if gg { Video::Ntsc } else { self.video }),
            region: region.unwrap_or(self.region),
            fm: fm.unwrap_or(!gg && self.fm),
        }
    }

    /// An error saying why the model can't have these options, if it can't.
    pub fn check(&self) -> Result<(), String> {
        if self.model == Model::Gg && self.video == Video::Pal {
            return Err("the Game Gear has no PAL model: its timing is NTSC's everywhere (video: ntsc)".into());
        }
        if self.model == Model::Gg && self.fm {
            return Err("the Game Gear has no FM sound unit (fm: false)".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 32 KB ROM with a header carrying region code `code`.
    fn rom_with_region(code: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[HEADER..HEADER + 8].copy_from_slice(b"TMR SEGA");
        rom[HEADER + 15] = code << 4 | 0xC;
        rom
    }

    #[test]
    fn the_header_region_picks_the_model_region_and_fm() {
        let o = |model, region, fm| Options { model, video: Video::Ntsc, region, fm };
        assert_eq!(Options::from_header(&rom_with_region(3)), o(Model::Sms1, Region::Japan, true));
        assert_eq!(Options::from_header(&rom_with_region(4)), o(Model::Sms2, Region::Export, false));
        assert_eq!(Options::from_header(&rom_with_region(5)), o(Model::Gg, Region::Japan, false));
        assert_eq!(Options::from_header(&rom_with_region(6)), o(Model::Gg, Region::Export, false));
        assert_eq!(Options::from_header(&rom_with_region(7)), o(Model::Gg, Region::Export, false));
        for code in [0, 1, 2, 8, 15] {
            assert_eq!(Options::from_header(&rom_with_region(code)), Options::default(), "code {code}");
        }
    }

    #[test]
    fn no_header_is_an_export_master_system_ii() {
        assert_eq!(Options::from_header(&[0; 0x4000]), Options::default());
        let mut rom = rom_with_region(5);
        rom[HEADER] = b'X';
        assert_eq!(Options::from_header(&rom), Options::default(), "no TMR SEGA");
        assert_eq!(Options::from_header(&rom_with_region(5)[..HEADER + 15]), Options::default(), "cut short");
        assert_eq!(Options::default().model, Model::Sms2);
    }

    #[test]
    fn a_small_roms_header_is_at_3ff0_or_1ff0() {
        for (size, at) in [(0x4000, 0x3FF0), (0x2000, 0x1FF0), (0x8000, 0x3FF0), (0x8000, 0x1FF0)] {
            let mut rom = vec![0u8; size];
            rom[at..at + 8].copy_from_slice(b"TMR SEGA");
            rom[at + 15] = 6 << 4 | 0xA;
            let o = Options::from_header(&rom);
            assert_eq!((o.model, o.region), (Model::Gg, Region::Export), "{size:#x} at {at:#x}");
        }
        // $7FF0 first, then $3FF0, then $1FF0
        let mut rom = rom_with_region(5);
        rom[0x3FF0..0x3FF8].copy_from_slice(b"TMR SEGA");
        rom[0x3FFF] = 3 << 4;
        assert_eq!(Options::from_header(&rom).model, Model::Gg, "$7FF0 over $3FF0");
        rom[HEADER] = b'X';
        assert_eq!(Options::from_header(&rom).model, Model::Sms1, "$3FF0 without $7FF0");
        rom[0x1FF0..0x1FF8].copy_from_slice(b"TMR SEGA");
        rom[0x1FFF] = 7 << 4;
        assert_eq!(Options::from_header(&rom).model, Model::Sms1, "$3FF0 over $1FF0");
        rom[0x3FF0] = b'X';
        assert_eq!(Options::from_header(&rom).model, Model::Gg, "$1FF0 last");
    }

    #[test]
    fn necroassemblers_cartridge_region_is_read_back() {
        use necroassembler::{assemble_str, source::NoFs};
        let rom = |region: Option<u8>| {
            let r = region.map_or(String::new(), |r| format!(".cartridge_region {r}\n"));
            let src = format!(".org $0 $7FFF\n.cartridge\n{r}di\nloop: jr loop\n");
            assemble_str(&src, "sms", &NoFs).unwrap_or_else(|_| panic!("{src}")).bytes
        };
        assert_eq!(Options::from_header(&rom(None)).model, Model::Sms2, ".cartridge's default region is 4");
        let j = Options::from_header(&rom(Some(3)));
        assert_eq!((j.model, j.region, j.fm), (Model::Sms1, Region::Japan, true));
        assert_eq!(Options::from_header(&rom(Some(5))).region, Region::Japan);
        let gg = Options::from_header(&rom(Some(7)));
        assert_eq!((gg.model, gg.region, gg.fm), (Model::Gg, Region::Export, false));
    }

    #[test]
    fn the_game_gear_has_neither_pal_nor_fm() {
        let gg = Options { model: Model::Gg, ..Options::default() };
        assert_eq!(gg.check(), Ok(()));
        let e = Options { video: Video::Pal, ..gg }.check().unwrap_err();
        assert!(e.contains("PAL"), "{e}");
        let e = Options { fm: true, ..gg }.check().unwrap_err();
        assert!(e.contains("FM"), "{e}");
        for model in [Model::Sms1, Model::Sms2] {
            assert_eq!(Options { model, video: Video::Pal, region: Region::Japan, fm: true }.check(), Ok(()));
        }
    }

    #[test]
    fn each_option_left_out_is_the_headers_but_a_game_gear_has_ntsc_and_no_fm() {
        let japan = Options::from_header(&rom_with_region(3));
        assert_eq!(japan.with_overrides(None, None, None, None), japan, "nothing chosen");
        let gg = japan.with_overrides(Some(Model::Gg), None, None, None);
        assert_eq!(gg, Options { model: Model::Gg, video: Video::Ntsc, region: Region::Japan, fm: false });
        assert_eq!(gg.check(), Ok(()), "a Japanese Master System's header runs on the Game Gear");
        let pal = Options { video: Video::Pal, ..japan };
        assert_eq!(pal.with_overrides(Some(Model::Gg), None, None, None).video, Video::Ntsc);
        assert!(japan.with_overrides(Some(Model::Gg), None, None, Some(true)).check().is_err(), "FM chosen");
        assert!(japan.with_overrides(Some(Model::Gg), Some(Video::Pal), None, None).check().is_err(), "PAL chosen");
        let sms2 = japan.with_overrides(Some(Model::Sms2), Some(Video::Pal), Some(Region::Export), None);
        assert_eq!(
            sms2,
            Options { model: Model::Sms2, video: Video::Pal, region: Region::Export, fm: true },
            "the header's FM"
        );
        assert!(!japan.with_overrides(None, None, None, Some(false)).fm);
    }

    #[test]
    fn names_round_trip() {
        for m in Model::ALL {
            assert_eq!(Model::parse(m.name()), Ok(m));
        }
        for v in [Video::Ntsc, Video::Pal] {
            assert_eq!(Video::parse(v.name()), Ok(v));
        }
        for r in [Region::Export, Region::Japan] {
            assert_eq!(Region::parse(r.name()), Ok(r));
        }
        assert!(Model::parse("sms3").unwrap_err().contains("sms3"));
        assert!(Video::parse("secam").is_err());
        assert!(Region::parse("korea").is_err());
    }
}
