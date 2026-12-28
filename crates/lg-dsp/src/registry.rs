//! Logic's plug-ins by their Audio Unit code (manufacturer | subtype | version, as a project's
//! AuCU chunk gives it) → Logic's own name for them. Studio's stand-ins are looked up by that
//! name (lg-app units.rs), so a project's plug-in is matched by what it is, not by the short
//! name its slot shows ("E-Piano", "Graph EQ", "St-Delay"); the shown name is the fallback.

/// Logic's mapping, one plug-in per line: manufacturer (as Apple writes it: EMAG / CLEM are
/// Logic's own, appl macOS's), subtype (decimal), version, Logic's name.
const TABLE: &str = include_str!("plugin_codes.txt");

/// One plug-in of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub mfr: &'static str,
    pub subtype: u32,
    pub version: u32,
    pub name: &'static str,
}

/// Every plug-in of the table.
pub fn entries() -> Vec<Entry> {
    TABLE
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Some(Entry { mfr: f.first()?, subtype: f.get(1)?.parse().ok()?, version: f.get(2)?.parse().ok()?, name: f.get(3)? })
        })
        .collect()
}

/// Whether a manufacturer code is Apple's (Logic's own plug-ins or macOS's Audio Units).
pub fn is_apple(mfr: &str) -> bool {
    matches!(mfr, "EMAG" | "CLEM" | "appl")
}

/// Logic's name for a plug-in code. Several plug-ins can share a manufacturer and subtype (the
/// Sampler's patches, the Pedalboard's pedals): the version picks one; else the one whose name
/// the slot's shown name starts or ends with; else the plain version 0.
pub fn logic_name(mfr: &str, subtype: u32, version: u32, shown: &str) -> Option<&'static str> {
    let same: Vec<Entry> = entries().into_iter().filter(|e| e.mfr == mfr && e.subtype == subtype).collect();
    if let Some(e) = same.iter().find(|e| e.version == version) {
        return Some(e.name);
    }
    let shown = shown.trim();
    if !shown.is_empty() {
        if let Some(e) = same.iter().find(|e| e.name == shown || e.name.starts_with(shown) || e.name.ends_with(shown)) {
            return Some(e.name);
        }
    }
    same.iter().find(|e| e.version == 0).or(same.first()).map(|e| e.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_give_logic_names() {
        assert!(entries().len() > 200);
        assert_eq!(logic_name("EMAG", 236, 0, "Channel EQ"), Some("Channel EQ"));
        // (the short names slots show)
        assert_eq!(logic_name("EMAG", 148, 0, "St-Delay"), Some("Stereo Delay"));
        assert_eq!(logic_name("EMAG", 213, 0, "E-Piano"), Some("Vintage Electric Piano"));
        assert_eq!(logic_name("EMAG", 259, 0, "SmpleDly"), Some("Sample Delay"));
        // (one code, several plug-ins: the version decides)
        assert_eq!(logic_name("EMAG", 214, 67, "ES2"), Some("Analog Basic"));
        assert_eq!(logic_name("EMAG", 214, 0, "ES2"), Some("ES2"));
        assert_eq!(logic_name("CLEM", 0x414E_4D4C, 0, "Drum Kit"), Some("Drum Kit Designer"));
        assert_eq!(logic_name("CLEM", 1231968114, 4, "Piano"), Some("Studio Piano"));
        assert_eq!(logic_name("XXXX", 1, 0, "Serum"), None);
        assert!(is_apple("EMAG") && !is_apple("XfsX"));
    }
}
