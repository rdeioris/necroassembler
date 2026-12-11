//! The beam's counters, from msvdp.txt (the values and their sources are in `sms/timing.rs`).
//!
//! - **The pixel and the H counter.** `pixel` 0-341 counts from the first pixel of the active
//!   display. The VDP's 9-bit pixel counter reads `pixel` up to $127, then jumps to $1D2 and counts
//!   to $1FF; the H counter is its top 8 bits: $00-$93, then $E9-$FF. Port $7F reads the H counter
//!   as it was latched when a TH line last rose (`Vdp::latch_h`), not the running one.
//! - **The line and the V counter.** A line starts at `LINE_START_PIXEL`, the left border's first
//!   pixel. Lines are numbered from the first of the active display: 262 a frame NTSC, 313 PAL.
//!   The V counter is 8 bits: it counts from $00 and jumps back once a frame, so it never reaches
//!   past the frame's lines: NTSC 192 lines $00-$DA then $D5-$FF, and so on for each height and
//!   video (`timing::VCOUNT_NTSC`, `VCOUNT_PAL`).
//! - **The height.** 192 lines, or in mode 4 on the 315-5246 and the 315-5378 with M2 (register 0
//!   bit 1) set, 224 with M1 (register 1 bit 4) or 240 with M3 (register 1 bit 3); both or neither
//!   is 192. The 315-5124 has only 192 (msvdp.txt: the other heights came with the Master System II
//!   and the Game Gear; its mode chart gives those bits no other height).

use super::super::options::{Model, Video};
use super::super::timing::{
    ACTIVE_PIXELS, LAYOUT_NTSC, LAYOUT_PAL, LINE_START_PIXEL, PIXEL_COUNTER_JUMP, PIXEL_COUNTER_LAST,
    RIGHT_BORDER_PIXELS, VCOUNT_NTSC, VCOUNT_PAL,
};

/// The 9-bit pixel counter at `pixel`.
pub fn pixel_counter(pixel: u16) -> u16 {
    if pixel <= PIXEL_COUNTER_LAST {
        pixel
    } else {
        pixel - PIXEL_COUNTER_LAST - 1 + PIXEL_COUNTER_JUMP
    }
}

/// The H counter at `pixel`.
pub fn h_counter(pixel: u16) -> u8 {
    (pixel_counter(pixel) >> 1) as u8
}

/// The active display's lines, from the model and registers 0 and 1.
pub fn height(model: Model, reg0: u8, reg1: u8) -> u16 {
    let (m4, m2, m1, m3) = (reg0 & 0x04 != 0, reg0 & 0x02 != 0, reg1 & 0x10 != 0, reg1 & 0x08 != 0);
    if model == Model::Sms1 || !m4 || !m2 {
        return 192;
    }
    match (m1, m3) {
        (true, false) => 224,
        (false, true) => 240,
        _ => 192,
    }
}

fn index(height: u16) -> usize {
    match height {
        224 => 1,
        240 => 2,
        _ => 0,
    }
}

/// The V counter on `line` (0 the first active line).
pub fn v_counter(line: u16, height: u16, video: Video) -> u8 {
    let (last, jump) = match video {
        Video::Ntsc => VCOUNT_NTSC[index(height)],
        Video::Pal => VCOUNT_PAL[index(height)],
    };
    let v = if line <= last { line } else { jump + (line - last - 1) };
    v as u8
}

/// What a line is, vertically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Active,
    BottomBorder,
    BottomBlank,
    Sync,
    TopBlank,
    TopBorder,
}

impl LineKind {
    const ALL: [LineKind; 6] = [
        LineKind::Active,
        LineKind::BottomBorder,
        LineKind::BottomBlank,
        LineKind::Sync,
        LineKind::TopBlank,
        LineKind::TopBorder,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LineKind::Active => "active display",
            LineKind::BottomBorder => "bottom border",
            LineKind::BottomBlank => "bottom blanking",
            LineKind::Sync => "vertical sync",
            LineKind::TopBlank => "top blanking",
            LineKind::TopBorder => "top border",
        }
    }
}

/// What `line` is for `height` and `video`.
pub fn line_kind(line: u16, height: u16, video: Video) -> LineKind {
    let layout = match video {
        Video::Ntsc => LAYOUT_NTSC[index(height)],
        Video::Pal => LAYOUT_PAL[index(height)],
    };
    let mut end = 0;
    for (k, n) in LineKind::ALL.into_iter().zip(layout) {
        end += n;
        if line < end {
            return k;
        }
    }
    LineKind::TopBorder
}

/// Where `pixel` is in its line: 0 the left border, 1 the active display, 2 the right border,
/// 3 the horizontal blanking and sync.
pub fn segment(pixel: u16) -> u8 {
    if pixel >= LINE_START_PIXEL {
        0
    } else if pixel < ACTIVE_PIXELS {
        1
    } else if pixel < ACTIVE_PIXELS + RIGHT_BORDER_PIXELS {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::timing::{lines, PIXELS_PER_LINE};
    use super::*;

    /// The documented sequence: runs of values, in order.
    fn runs(r: &[(u16, u16)]) -> Vec<u8> {
        r.iter().flat_map(|&(a, b)| (a..=b).map(|v| v as u8)).collect()
    }

    fn sequence(height: u16, video: Video) -> Vec<u8> {
        (0..lines(video) as u16).map(|l| v_counter(l, height, video)).collect()
    }

    #[test]
    fn every_lines_v_counter_as_msvdp_txt_gives_it() {
        let cases = [
            (192, Video::Ntsc, vec![(0x00, 0xDA), (0xD5, 0xFF)]),
            (224, Video::Ntsc, vec![(0x00, 0xEA), (0xE5, 0xFF)]),
            (240, Video::Ntsc, vec![(0x00, 0xFF), (0x00, 0x05)]),
            (192, Video::Pal, vec![(0x00, 0xF2), (0xBA, 0xFF)]),
            (224, Video::Pal, vec![(0x00, 0xFF), (0x00, 0x02), (0xCA, 0xFF)]),
            (240, Video::Pal, vec![(0x00, 0xFF), (0x00, 0x0A), (0xD2, 0xFF)]),
        ];
        for (height, video, want) in cases {
            let want = runs(&want);
            assert_eq!(want.len(), lines(video) as usize, "{height} {video:?}: a value a line");
            assert_eq!(sequence(height, video), want, "{height} {video:?}");
        }
    }

    #[test]
    fn the_h_counter_counts_00_to_93_then_e9_to_ff() {
        let got: Vec<u8> = (0..PIXELS_PER_LINE as u16).map(h_counter).collect();
        let want: Vec<u8> = runs(&[(0x00, 0x93), (0xE9, 0xFF)]).into_iter().flat_map(|v| [v, v]).collect();
        assert_eq!(got, want, "two pixels each");
        assert_eq!((h_counter(255), h_counter(256), h_counter(LINE_START_PIXEL)), (0x7F, 0x80, 0xF9));
        assert_eq!((pixel_counter(0x127), pixel_counter(0x128), pixel_counter(341)), (0x127, 0x1D2, 0x1FF));
    }

    #[test]
    fn heights_per_model() {
        for (r0, r1, want) in
            [(0x06, 0x10, 224), (0x06, 0x08, 240), (0x06, 0x18, 192), (0x04, 0x10, 192), (0x02, 0x10, 192)]
        {
            assert_eq!(height(Model::Sms2, r0, r1), want, "{r0:02X} {r1:02X}");
            assert_eq!(height(Model::Gg, r0, r1), want);
            assert_eq!(height(Model::Sms1, r0, r1), 192, "the 315-5124 has 192 lines only");
        }
    }

    #[test]
    fn the_vertical_layout() {
        let kinds = |height, video: Video| -> Vec<(LineKind, usize)> {
            let mut v: Vec<(LineKind, usize)> = vec![];
            for l in 0..lines(video) as u16 {
                match v.last_mut() {
                    Some((k, n)) if *k == line_kind(l, height, video) => *n += 1,
                    _ => v.push((line_kind(l, height, video), 1)),
                }
            }
            v
        };
        use LineKind::*;
        assert_eq!(
            kinds(192, Video::Ntsc),
            [(Active, 192), (BottomBorder, 24), (BottomBlank, 3), (Sync, 3), (TopBlank, 13), (TopBorder, 27)]
        );
        assert_eq!(
            kinds(224, Video::Pal),
            [(Active, 224), (BottomBorder, 32), (BottomBlank, 3), (Sync, 3), (TopBlank, 13), (TopBorder, 38)]
        );
        for h in [192, 224, 240] {
            for video in [Video::Ntsc, Video::Pal] {
                let k = kinds(h, video);
                assert_eq!(k[0], (Active, h as usize));
                assert_eq!(k.iter().map(|p| p.1).sum::<usize>(), lines(video) as usize);
            }
        }
    }

    #[test]
    fn segments() {
        let seg: Vec<u8> = (0..PIXELS_PER_LINE as u16).map(segment).collect();
        let count = |s| seg.iter().filter(|&&x| x == s).count();
        assert_eq!([count(0), count(1), count(2), count(3)], [13, 256, 15, 58]);
        assert_eq!((segment(328), segment(329)), (3, 0));
    }
}
