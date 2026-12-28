//! The sounds release's manifest, `echoes-sounds.sha256`: one line per file, `<sha256>  <name>  <size in bytes>`.
//! Lines named `*.partN` are the parts of the archive, in order; the one line without `.partN` is the joined
//! archive (its hash and size). The app's downloader (lg-app soundsfetch.rs) and fetch.sh both read it.

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub sha256: String,
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub parts: Vec<Entry>,
    pub whole: Entry,
}

fn is_part(name: &str) -> Option<u32> {
    let (_, n) = name.rsplit_once(".part")?;
    n.parse().ok()
}

pub fn parse(text: &str) -> Result<Manifest, String> {
    let mut parts: Vec<(u32, Entry)> = Vec::new();
    let mut whole = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [hash, name, size] = f[..] else { return Err(format!("bad manifest line: {line}")) };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("bad checksum for {name}"));
        }
        if name.contains(['/', '\\']) || name.starts_with('.') {
            return Err(format!("bad file name {name}"));
        }
        let e = Entry { sha256: hash.to_ascii_lowercase(), name: name.to_string(), size: size.parse().map_err(|_| format!("bad size for {name}"))? };
        match is_part(name) {
            Some(n) => parts.push((n, e)),
            None if whole.is_none() => whole = Some(e),
            None => return Err("the manifest names two joined archives".into()),
        }
    }
    parts.sort_by_key(|p| p.0);
    let whole = whole.ok_or("the manifest has no joined archive line")?;
    if parts.is_empty() {
        return Err("the manifest lists no parts".into());
    }
    if parts.iter().map(|p| p.1.size).sum::<u64>() != whole.size {
        return Err("the parts' sizes don't add up to the archive's".into());
    }
    Ok(Manifest { parts: parts.into_iter().map(|p| p.1).collect(), whole })
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn parts_come_in_order_and_the_whole_is_found() {
        let t = format!("{H}  s.tar.part2  5\n{H}  s.tar.part1  10\n\n{H}  s.tar  15\n");
        let m = parse(&t).unwrap();
        assert_eq!(m.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["s.tar.part1", "s.tar.part2"]);
        assert_eq!(m.whole.name, "s.tar");
        assert_eq!(m.whole.size, 15);
    }

    #[test]
    fn bad_manifests_are_refused() {
        assert!(parse("").is_err());
        assert!(parse(&format!("{H}  s.tar.part1  10")).is_err());
        assert!(parse(&format!("{H}  s.tar.part1  10\n{H}  s.tar  11")).is_err());
        assert!(parse(&format!("xyz  s.tar.part1  10\n{H}  s.tar  10")).is_err());
        assert!(parse(&format!("{H}  ../s.tar.part1  10\n{H}  s.tar  10")).is_err());
    }
}
