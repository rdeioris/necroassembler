//! The Amiga's lanes, in display order. `bus`, `IRQ`, `line`, `slots` and `pad` are shared with
//! the Mega Drive or the PlayStation; `Audio` is the waveform the timeline draws, so Paula's
//! channel events go on their own lane, `Paula`.

use crate::Lane;

/// The Amiga's lanes, in display order: the 68000 and its bus, Paula's interrupts, Agnus (slots,
/// copper, blitter), the custom registers, the beam, Paula's sound (its events, then the waveform),
/// the CIAs and the input.
pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::M68k,
        Lane::Bus,
        Lane::Wait,
        Lane::Exception,
        Lane::Irq,
        Lane::Slots,
        Lane::Copper,
        Lane::Blitter,
        Lane::Custom,
        Lane::Line,
        Lane::Paula,
        Lane::Audio,
        Lane::CiaA,
        Lane::CiaB,
        Lane::Pad,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifteen_lanes_with_distinct_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(names.len(), 15);
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 15, "{names:?}");
        assert_eq!(names[0], "68k");
        assert_eq!(Lane::parse("copper", &lanes()), Some(Lane::Copper));
        assert_eq!(Lane::parse("Paula", &lanes()), Some(Lane::Paula));
        assert_eq!(Lane::parse("Audio", &lanes()), Some(Lane::Audio));
    }
}
