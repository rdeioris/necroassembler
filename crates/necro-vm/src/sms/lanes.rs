//! The Master System's lanes, in display order (the spec's "Lanes"): the Z80 and its bus first,
//! the interrupts, the VDP, its slots and lines, the mapper, the sound chips, the audio and the
//! pads. `mapper` and `FM` are this machine's own; the others are shared by name with the Mega
//! Drive (`Z80`, `VDP`, `slots`, `line`, `PSG`) and the PlayStation (`bus`, `IRQ`, `Audio`, `pad`).
//! Every lane is listed from the start; a lane fills as its task brings what draws on it.

use crate::Lane;

/// The Master System's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::Z80,
        Lane::Bus,
        Lane::Irq,
        Lane::Vdp,
        Lane::Slots,
        Lane::Line,
        Lane::Mapper,
        Lane::Psg,
        Lane::Fm,
        Lane::Audio,
        Lane::Pad,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eleven_lanes_with_distinct_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(names, ["Z80", "bus", "IRQ", "VDP", "slots", "line", "mapper", "PSG", "FM", "Audio", "pad"]);
        for l in lanes() {
            assert_eq!(Lane::parse(&l.name(), &lanes()), Some(l));
        }
    }
}
