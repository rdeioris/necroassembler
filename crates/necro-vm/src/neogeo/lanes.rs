//! The Neo Geo's lanes, in display order: the 68000 and its bus, the video chip, the Z80 and the YM2610, the
//! audio, then the system latch and the pads.

use crate::Lane;

pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::M68k,
        Lane::Bus,
        Lane::Wait,
        Lane::Exception,
        Lane::Irq,
        Lane::Video,
        Lane::Slots,
        Lane::Sprites,
        Lane::Line,
        Lane::Z80,
        Lane::Z80Bus,
        Lane::SoundCmd,
        Lane::Ym2610,
        Lane::Adpcm,
        Lane::Audio,
        Lane::System,
        Lane::Pad,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lanes_have_the_specs_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            [
                "68k",
                "bus",
                "wait",
                "exception",
                "IRQ",
                "video",
                "slots",
                "sprites",
                "line",
                "Z80",
                "Z80 bus",
                "sound cmd",
                "YM2610",
                "ADPCM",
                "Audio",
                "system",
                "pad"
            ]
        );
    }
}
