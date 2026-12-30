//! Which machine runs: the model, its region, the MVS's DIP switches, and the real ROMs that take the place
//! of ours.

use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// The home console.
    Aes,
    /// The arcade board, with one slot.
    Mvs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Japan,
    Us,
    Europe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub model: Model,
    pub region: Region,
    /// The MVS's switches, 1 = on, switch 1 in bit 0; none on the AES.
    pub dips: Option<u8>,
}

impl Default for Options {
    fn default() -> Options {
        Options { model: Model::Aes, region: Region::Us, dips: None }
    }
}

impl Model {
    pub const ALL: [Model; 2] = [Model::Aes, Model::Mvs];

    pub fn name(self) -> &'static str {
        match self {
            Model::Aes => "aes",
            Model::Mvs => "mvs",
        }
    }

    pub fn parse(s: &str) -> Result<Model, String> {
        Model::ALL.into_iter().find(|m| m.name() == s).ok_or_else(|| format!("unknown model '{s}': aes or mvs"))
    }
}

impl Region {
    /// In the order of the system ROM's country codes.
    pub const ALL: [Region; 3] = [Region::Japan, Region::Us, Region::Europe];

    pub fn name(self) -> &'static str {
        match self {
            Region::Japan => "japan",
            Region::Us => "us",
            Region::Europe => "europe",
        }
    }

    pub fn parse(s: &str) -> Result<Region, String> {
        Region::ALL
            .into_iter()
            .find(|r| r.name() == s)
            .ok_or_else(|| format!("unknown region '{s}': japan, us or europe"))
    }
}

impl Options {
    pub fn check(&self) -> Result<(), String> {
        if self.model == Model::Aes && self.dips.is_some() {
            return Err("the AES has no DIP switches (dips is for the mvs)".into());
        }
        Ok(())
    }
}

/// Real ROMs, each instead of ours.
#[derive(Clone, Default)]
pub struct Roms {
    /// The model's system ROM.
    pub system: Option<Vec<u8>>,
    /// The MVS board's sound ROM and fix tiles.
    pub sm1: Option<Vec<u8>>,
    pub sfix: Option<Vec<u8>>,
    /// The sprites' shrink table.
    pub lo: Option<Vec<u8>>,
}

/// The board's ROMs as the machine reads them, never saved.
#[derive(Clone)]
pub struct Board {
    /// 128 KB, in the 68000's byte order.
    pub system: Arc<[u8]>,
    pub sm1: Arc<[u8]>,
    pub sfix: Arc<[u8]>,
    /// 64 KB: 256 tables of 256 lines.
    pub lo: Arc<[u8]>,
    /// The system ROM is ours: its region is a byte of it, and its calls have names.
    pub ours: bool,
}

/// Where our system ROM keeps the country code (as SNK's keep theirs, the wiki's System ROM page).
const COUNTRY: usize = 0x401;
/// The model's flag: 0 or $80.
const SYSTEM_TYPE: usize = 0x400;

impl Board {
    pub fn new(opts: &Options, roms: Roms) -> Result<Board, String> {
        use super::system;
        let sized = |what: &str, data: Vec<u8>, sizes: &[usize]| -> Result<Vec<u8>, String> {
            if sizes.contains(&data.len()) {
                return Ok(data);
            }
            let sizes: Vec<String> = sizes.iter().map(|s| format!("{} KB", s / 1024)).collect();
            Err(format!("the {what} has {} bytes, not {}", data.len(), sizes.join(" or ")))
        };
        let ours = roms.system.is_none();
        let system = match roms.system {
            Some(data) => {
                let mut data = sized("system ROM", data, &[128 * 1024])?;
                // the reset vector is $C00402: a dump with its words swapped starts it with $C0
                match (data[4], data[5]) {
                    (0x00, 0xC0) => {}
                    (0xC0, 0x00) => data.as_chunks_mut::<2>().0.iter_mut().for_each(|w| w.swap(0, 1)),
                    _ => return Err("the system ROM doesn't start at $C00402".into()),
                }
                data
            }
            None => {
                let mut data = system::SYSTEM.to_vec();
                data.resize(128 * 1024, 0xFF);
                data[SYSTEM_TYPE] = if opts.model == Model::Mvs { 0x80 } else { 0 };
                data[COUNTRY] = opts.region as u8;
                data
            }
        };
        let sm1 = match roms.sm1 {
            Some(data) => sized("sound ROM (sm1)", data, &[128 * 1024])?,
            None => system::SOUND.to_vec(),
        };
        let sfix = match roms.sfix {
            Some(data) => sized("board's fix tiles (sfix)", data, &[128 * 1024])?,
            None => system::fix_tiles(),
        };
        let lo = match roms.lo {
            Some(mut data) => {
                data = sized("shrink table (lo)", data, &[64 * 1024, 128 * 1024])?;
                data.truncate(64 * 1024);
                data
            }
            None => system::shrink_table(),
        };
        Ok(Board { system: system.into(), sm1: sm1.into(), sfix: sfix.into(), lo: lo.into(), ours })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for m in Model::ALL {
            assert_eq!(Model::parse(m.name()), Ok(m));
        }
        for r in Region::ALL {
            assert_eq!(Region::parse(r.name()), Ok(r));
        }
        assert!(Model::parse("cd").unwrap_err().contains("cd"));
        assert!(Region::parse("asia").is_err());
    }

    #[test]
    fn dips_are_the_mvss() {
        let o = Options { dips: Some(1), ..Options::default() };
        assert!(o.check().unwrap_err().contains("DIP"));
        assert!(Options { model: Model::Mvs, ..o }.check().is_ok());
    }

    #[test]
    fn a_real_rom_of_the_wrong_size_is_refused() {
        let o = Options::default();
        let short = vec![0; 1000];
        for (what, roms) in [
            ("system", Roms { system: Some(short.clone()), ..Roms::default() }),
            ("sm1", Roms { sm1: Some(short.clone()), ..Roms::default() }),
            ("sfix", Roms { sfix: Some(short.clone()), ..Roms::default() }),
            ("lo", Roms { lo: Some(short.clone()), ..Roms::default() }),
        ] {
            let Err(e) = Board::new(&o, roms) else { panic!("{what} accepted") };
            assert!(e.contains(what) && e.contains("1000"), "{e}");
        }
    }

    #[test]
    fn a_dump_with_swapped_words_is_put_right() {
        let mut rom = vec![0u8; 128 * 1024];
        rom[..8].copy_from_slice(&[0x00, 0x10, 0xF3, 0x00, 0x00, 0xC0, 0x04, 0x02]);
        let swapped: Vec<u8> = rom.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
        let load = |r: Vec<u8>| Board::new(&Options::default(), Roms { system: Some(r), ..Roms::default() });
        assert_eq!(load(swapped).unwrap().system[..], rom[..]);
        assert_eq!(load(rom.clone()).unwrap().system[..], rom[..]);
        assert!(load(vec![0; 128 * 1024]).is_err());
    }

    #[test]
    fn our_system_rom_says_the_model_and_the_region() {
        let o = Options { model: Model::Mvs, region: Region::Europe, dips: None };
        let b = Board::new(&o, Roms::default()).unwrap();
        assert!(b.ours);
        assert_eq!((b.system[0x400], b.system[0x401]), (0x80, 2));
        assert_eq!((b.system.len(), b.lo.len()), (128 * 1024, 64 * 1024));
    }
}
