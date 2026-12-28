//! MIDI Polyphonic Expression (MPE spec, MIDI Association): zones, the MPE Configuration Message
//! (RPN 6) and per-channel pitch bend ranges (RPN 0).
//!
//! A zone is a manager channel and its member channels: the Lower zone's manager is channel 1
//! (0 here) with members 2, 3 …; the Upper zone's manager is channel 16 (15) with members 15,
//! 14 …. Messages on the manager channel apply to every note of the zone; a member channel
//! carries one note and its own pitch bend (glide), channel pressure (press) and CC 74 (slide).
//! Members bend ±48 semitones by default, the manager ±2.
//!
//! Logic's MIDI Mono Mode (On, common base channel 1 / 16) is the same thing seen from an
//! instrument: the base channel is the manager channel and Mono Mode Bend Range the members'
//! range.

/// One MPE zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    /// The manager channel: 0 (Lower zone) or 15 (Upper zone).
    pub manager: u8,
    /// How many member channels (1..15).
    pub members: u8,
    /// Member channels' pitch bend range in semitones (default 48).
    pub member_range: f32,
    /// The manager channel's pitch bend range in semitones (default 2).
    pub manager_range: f32,
}

pub const DEFAULT_MEMBER_RANGE: f32 = 48.0;
pub const DEFAULT_MANAGER_RANGE: f32 = 2.0;

impl Zone {
    pub fn lower(members: u8) -> Zone {
        Zone { manager: 0, members: members.clamp(1, 15), member_range: DEFAULT_MEMBER_RANGE, manager_range: DEFAULT_MANAGER_RANGE }
    }
    pub fn upper(members: u8) -> Zone {
        Zone { manager: 15, members: members.clamp(1, 15), member_range: DEFAULT_MEMBER_RANGE, manager_range: DEFAULT_MANAGER_RANGE }
    }
    /// The zone Logic's MIDI Mono Mode makes: base channel 0 (On, common base channel 1) or 15
    /// (common base channel 16), all other channels members, `range` = Mono Mode Bend Range.
    pub fn mono_mode(base: u8, range: f32) -> Zone {
        Zone { manager: if base >= 15 { 15 } else { 0 }, members: 15, member_range: range, manager_range: DEFAULT_MANAGER_RANGE }
    }
    /// `ch` (0..15) is one of the zone's member channels.
    pub fn is_member(&self, ch: u8) -> bool {
        let n = self.members.clamp(1, 15);
        if self.manager == 0 {
            ch >= 1 && ch <= n
        } else {
            ch < 15 && ch >= 15 - n
        }
    }
    pub fn is_manager(&self, ch: u8) -> bool {
        ch == self.manager
    }
    /// A 14-bit pitch bend (-8192..8191) on channel `ch` in semitones.
    pub fn bend_semis(&self, ch: u8, value: i16) -> f32 {
        let r = if self.is_member(ch) { self.member_range } else { self.manager_range };
        value as f32 / 8192.0 * r
    }
}

/// Both zones of a receiver (MPE allows a Lower and an Upper zone at once; they split the 16
/// channels between them).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zones {
    pub lower: Option<Zone>,
    pub upper: Option<Zone>,
}

impl Zones {
    pub fn any(&self) -> bool {
        self.lower.is_some() || self.upper.is_some()
    }
    /// The zone channel `ch` belongs to (as manager or member).
    pub fn zone_of(&self, ch: u8) -> Option<Zone> {
        [self.lower, self.upper].into_iter().flatten().find(|z| z.is_manager(ch) || z.is_member(ch))
    }
    /// The zone `ch` is a member channel of.
    pub fn member_zone(&self, ch: u8) -> Option<Zone> {
        [self.lower, self.upper].into_iter().flatten().find(|z| z.is_member(ch))
    }
    pub fn is_member(&self, ch: u8) -> bool {
        self.member_zone(ch).is_some()
    }
    /// An MPE Configuration Message on `ch`: `members` member channels for the zone managed
    /// there (0 turns it off). The other zone shrinks so they don't overlap (spec).
    pub fn configure(&mut self, ch: u8, members: u8) {
        let members = members.min(15);
        match ch {
            0 => {
                self.lower = (members > 0).then(|| Zone::lower(members));
                if let (Some(l), Some(u)) = (self.lower, self.upper.as_mut()) {
                    // upper members 15-n..14 must stay above lower's 1..m
                    u.members = u.members.min(14u8.saturating_sub(l.members));
                    if u.members == 0 {
                        self.upper = None;
                    }
                }
            }
            15 => {
                self.upper = (members > 0).then(|| Zone::upper(members));
                if let (Some(u), Some(l)) = (self.upper, self.lower.as_mut()) {
                    l.members = l.members.min(14u8.saturating_sub(u.members));
                    if l.members == 0 {
                        self.lower = None;
                    }
                }
            }
            _ => {}
        }
    }
    /// RPN 0 (pitch bend sensitivity) on `ch`: a member channel sets every member's range of its
    /// zone, the manager channel the manager's.
    pub fn set_range(&mut self, ch: u8, semis: f32) {
        for z in [self.lower.as_mut(), self.upper.as_mut()].into_iter().flatten() {
            if z.is_member(ch) {
                z.member_range = semis;
            } else if z.is_manager(ch) {
                z.manager_range = semis;
            }
        }
    }
}

/// What a controller message did to the RPN state of a channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rpn {
    /// RPN 6 = n (MPE Configuration Message).
    Mcm(u8),
    /// RPN 0 = semitones + cents / 100 (pitch bend sensitivity).
    BendRange(f32),
}

/// Follows CC 101 / 100 (RPN select), CC 6 / 38 (data entry) per channel.
#[derive(Clone, Copy, Debug)]
pub struct RpnParser {
    sel: [(u8, u8); 16],
    msb: [u8; 16],
}

impl Default for RpnParser {
    fn default() -> Self {
        RpnParser { sel: [(127, 127); 16], msb: [0; 16] }
    }
}

impl RpnParser {
    /// A controller on channel `ch`: Some when it completed an RPN 0 or RPN 6 value. The CCs are
    /// still passed on as usual (instruments ignore 100 / 101 / 6 / 38).
    pub fn controller(&mut self, ch: u8, cc: u8, value: u8) -> Option<Rpn> {
        let c = (ch & 15) as usize;
        match cc {
            101 => self.sel[c].0 = value,
            100 => self.sel[c].1 = value,
            // NRPN select cancels the RPN
            98 | 99 => self.sel[c] = (127, 127),
            6 => {
                self.msb[c] = value;
                return match self.sel[c] {
                    (0, 6) => Some(Rpn::Mcm(value)),
                    (0, 0) => Some(Rpn::BendRange(value as f32)),
                    _ => None,
                };
            }
            38 => {
                if self.sel[c] == (0, 0) {
                    return Some(Rpn::BendRange(self.msb[c] as f32 + value.min(99) as f32 / 100.0));
                }
            }
            _ => {}
        }
        None
    }
}

/// The MPE Configuration Message for a zone: (channel, cc, value) triples (RPN 6 then RPN null).
pub fn mcm(manager: u8, members: u8) -> [(u8, u8, u8); 5] {
    let c = manager & 15;
    [(c, 101, 0), (c, 100, 6), (c, 6, members.min(15)), (c, 101, 127), (c, 100, 127)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpn6_configures_lower_and_upper_zones() {
        let mut p = RpnParser::default();
        let mut z = Zones::default();
        for (c, cc, v) in mcm(0, 7) {
            if let Some(Rpn::Mcm(n)) = p.controller(c, cc, v) {
                z.configure(c, n);
            }
        }
        let l = z.lower.unwrap();
        assert!(l.is_manager(0) && l.is_member(1) && l.is_member(7) && !l.is_member(8));
        assert_eq!(l.member_range, 48.0);
        assert_eq!(l.manager_range, 2.0);
        // an upper zone takes the rest; a bigger lower zone shrinks it
        z.configure(15, 7);
        assert!(z.upper.unwrap().is_member(8) && z.upper.unwrap().is_member(14));
        z.configure(0, 10);
        assert_eq!(z.upper.unwrap().members, 4);
        // 0 members: off
        z.configure(0, 0);
        assert!(z.lower.is_none());
    }

    #[test]
    fn rpn0_sets_member_or_manager_range() {
        let mut z = Zones::default();
        z.configure(0, 15);
        z.set_range(3, 24.0);
        z.set_range(0, 12.0);
        let l = z.lower.unwrap();
        assert_eq!((l.member_range, l.manager_range), (24.0, 12.0));
        assert!((l.bend_semis(4, 8191) - 24.0).abs() < 0.01);
        assert!((l.bend_semis(0, -8192) + 12.0).abs() < 0.01);
        let mut p = RpnParser::default();
        assert_eq!(p.controller(2, 101, 0), None);
        assert_eq!(p.controller(2, 100, 0), None);
        assert_eq!(p.controller(2, 6, 12), Some(Rpn::BendRange(12.0)));
        assert_eq!(p.controller(2, 38, 50), Some(Rpn::BendRange(12.5)));
    }

    #[test]
    fn mono_mode_is_a_full_zone() {
        let z = Zone::mono_mode(15, 48.0);
        assert!(z.is_manager(15) && z.is_member(0) && z.is_member(14));
        let z = Zone::mono_mode(0, 24.0);
        assert!(z.is_member(15) && !z.is_member(0));
    }
}
