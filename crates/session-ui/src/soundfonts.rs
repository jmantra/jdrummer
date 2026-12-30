//! Drum kits from SoundFont folders: SF2 files found at run time, not compiled in.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One playable preset inside a SoundFont file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundFontKit {
    pub id: String,
    pub name: String,
    pub file: String,
    pub bank: i32,
    pub program: i32,
}

static EXTRA: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CACHE: Mutex<Option<(HashMap<String, PathBuf>, Vec<SoundFontKit>)>> = Mutex::new(None);

fn invalidate_cache() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
static TEST_ROOTS: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);
#[cfg(test)]
static TEST_USER: Mutex<Option<PathBuf>> = Mutex::new(None);
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

fn push_near(dirs: &mut Vec<PathBuf>, dir: &Path) {
    dirs.push(dir.join("Soundfonts"));
    dirs.push(dir.join("Contents/Resources/Soundfonts"));
    dirs.push(dir.join("Contents/Resources/soundfonts"));
    dirs.push(dir.join("Resources/Soundfonts"));
    dirs.push(dir.join("Resources/soundfonts"));
    dirs.push(dir.to_path_buf());
}

/// Remember a plug-in or app path so `Soundfonts` beside it, or inside a bundle, can be found.
pub fn consider_near(path: &Path) {
    let mut dir = if path.is_dir() { Some(path.to_path_buf()) } else { path.parent().map(Path::to_path_buf) };
    let mut extras = EXTRA.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..6 {
        let Some(d) = dir else { break };
        push_near(&mut extras, &d);
        dir = d.parent().map(Path::to_path_buf);
    }
    extras.sort();
    extras.dedup();
    drop(extras);
    invalidate_cache();
}

fn valid(dir: &Path) -> bool {
    dir.is_dir()
        && std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.path().extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("sf2")))
}

fn data_home() -> Option<PathBuf> {
    if cfg!(windows) {
        if let Some(d) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(d));
        }
        return std::env::var_os("USERPROFILE")
            .filter(|v| !v.is_empty())
            .map(|h| PathBuf::from(h).join("AppData/Local"));
    }
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    Some(if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support")
    } else {
        PathBuf::from(home).join(".local/share")
    })
}

/// The folder custom kits are copied into.
pub fn user_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_USER.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(dir);
    }
    Some(data_home()?.join("jdrummer/Soundfonts"))
}

/// Create the user Soundfonts folder if it is missing.
pub fn ensure_user_dir() -> Option<PathBuf> {
    let dir = user_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn candidate_dirs() -> Vec<PathBuf> {
    #[cfg(test)]
    if let Some(dirs) = TEST_ROOTS.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return dirs;
    }
    let mut dirs = Vec::new();
    if let Some(v) = std::env::var_os("JDRUMMER_SOUNDFONTS").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(v));
    }
    dirs.extend(EXTRA.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
    if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        let mut d = Some(exe);
        for _ in 0..6 {
            let Some(cur) = d else { break };
            push_near(&mut dirs, &cur);
            d = cur.parent().map(Path::to_path_buf);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("Soundfonts"));
        if let Some(parent) = cwd.parent() {
            dirs.push(parent.join("Soundfonts"));
        }
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Soundfonts"));
    if let Some(d) = user_dir() {
        dirs.push(d);
    }
    dirs
}

fn roots() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for dir in candidate_dirs() {
        if valid(&dir) && !dirs.iter().any(|d| d == &dir) {
            dirs.push(dir);
        }
    }
    // User kits win when the same filename is also in a bundled folder.
    if let Some(user) = user_dir() {
        if let Some(i) = dirs.iter().position(|d| d == &user) {
            let user = dirs.remove(i);
            dirs.push(user);
        }
    }
    dirs
}

/// The first Soundfonts folder that holds kits, if any.
pub fn root() -> Option<PathBuf> {
    roots().into_iter().next()
}

fn read_chunk_header(f: &mut std::fs::File) -> std::io::Result<Option<([u8; 4], u32)>> {
    use std::io::Read;
    let mut hdr = [0u8; 8];
    match f.read_exact(&mut hdr) {
        Ok(()) => Ok(Some((hdr[0..4].try_into().unwrap(), u32::from_le_bytes(hdr[4..8].try_into().unwrap())))),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
        Err(e) => Err(e),
    }
}

fn read_presets(path: &Path) -> Vec<(i32, i32, String)> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return Vec::new() };
    let mut riff = [0u8; 12];
    if f.read_exact(&mut riff).is_err() || &riff[0..4] != b"RIFF" || &riff[8..12] != b"sfbk" {
        return Vec::new();
    }
    loop {
        let Ok(Some((cid, size))) = read_chunk_header(&mut f) else { return Vec::new() };
        let start = match f.stream_position() {
            Ok(p) => p,
            Err(_) => return Vec::new(),
        };
        let end = start + size as u64;
        if &cid == b"LIST" {
            let mut kind = [0u8; 4];
            if f.read_exact(&mut kind).is_err() {
                return Vec::new();
            }
            if &kind == b"pdta" {
                while f.stream_position().ok().is_some_and(|p| p + 8 <= end) {
                    let Ok(Some((iid, isize))) = read_chunk_header(&mut f) else { return Vec::new() };
                    let p0 = match f.stream_position() {
                        Ok(p) => p,
                        Err(_) => return Vec::new(),
                    };
                    if &iid == b"phdr" {
                        let mut data = vec![0u8; isize as usize];
                        if f.read_exact(&mut data).is_err() {
                            return Vec::new();
                        }
                        let mut presets = Vec::new();
                        let n = data.len() / 38;
                        for k in 0..n.saturating_sub(1) {
                            let rec = &data[k * 38..(k + 1) * 38];
                            let name = rec[..20].split(|b| *b == 0).next().unwrap_or(&[]);
                            let name = String::from_utf8_lossy(name).trim().to_string();
                            let program = u16::from_le_bytes(rec[20..22].try_into().unwrap()) as i32;
                            let bank = u16::from_le_bytes(rec[22..24].try_into().unwrap()) as i32;
                            presets.push((bank, program, name));
                        }
                        return presets;
                    }
                    let next = p0 + isize as u64 + (isize as u64 % 2);
                    if f.seek(SeekFrom::Start(next)).is_err() {
                        return Vec::new();
                    }
                }
            }
        }
        let next = end + (size as u64 % 2);
        if f.seek(SeekFrom::Start(next)).is_err() {
            return Vec::new();
        }
    }
}

fn display_name(file: &str, preset: &str, many: bool) -> String {
    let stem = Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or(file);
    let base = stem.replace('_', " ");
    if many && !preset.is_empty() {
        format!("{base} / {preset}")
    } else {
        base
    }
}

fn drum_presets(presets: Vec<(i32, i32, String)>) -> Vec<(i32, i32, String)> {
    if presets.len() <= 1 {
        return presets;
    }
    presets.into_iter().filter(|(bank, _, _)| *bank == 128 || *bank == 120).collect()
}

fn scan(dir: &Path) -> Vec<SoundFontKit> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("sf2")))
        .collect();
    files.sort();
    let mut kits = Vec::new();
    for path in files {
        let Some(file) = path.file_name().and_then(|s| s.to_str()).map(str::to_string) else { continue };
        let presets = drum_presets(read_presets(&path));
        if presets.is_empty() {
            continue;
        }
        let many = presets.len() > 1;
        for (bank, program, preset) in presets {
            kits.push(SoundFontKit {
                id: format!("sf2:{file}:{bank}:{program}"),
                name: display_name(&file, &preset, many),
                file: file.clone(),
                bank,
                program,
            });
        }
    }
    kits
}

fn scan_merged() -> (HashMap<String, PathBuf>, Vec<SoundFontKit>) {
    let mut paths = HashMap::new();
    let mut kits = Vec::new();
    for dir in roots() {
        let scanned = scan(&dir);
        let mut seen = Vec::new();
        for kit in &scanned {
            if !seen.iter().any(|f| f == &kit.file) {
                seen.push(kit.file.clone());
                paths.insert(kit.file.clone(), dir.join(&kit.file));
            }
        }
        kits.retain(|k: &SoundFontKit| !seen.iter().any(|f| f == &k.file));
        kits.extend(scanned);
    }
    kits.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()).then(a.id.cmp(&b.id)));
    (paths, kits)
}

fn merged() -> (HashMap<String, PathBuf>, Vec<SoundFontKit>) {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = cache.as_ref() {
        return hit.clone();
    }
    let scanned = scan_merged();
    *cache = Some(scanned.clone());
    scanned
}

/// Every SoundFont kit currently on disk.
pub fn kits() -> Vec<SoundFontKit> {
    #[cfg(not(test))]
    let _ = ensure_user_dir();
    #[cfg(test)]
    if TEST_ROOTS.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        let _ = ensure_user_dir();
    }
    merged().1
}

/// Split `sf2:<file>:<bank>:<program>`.
pub fn parse_id(id: &str) -> Option<(&str, i32, i32)> {
    let rest = id.strip_prefix("sf2:")?;
    let (head, program) = rest.rsplit_once(':')?;
    let (file, bank) = head.rsplit_once(':')?;
    Some((file, bank.parse().ok()?, program.parse().ok()?))
}

/// The kit with this id, if the file is still in a Soundfonts folder.
pub fn find(id: &str) -> Option<SoundFontKit> {
    kits().into_iter().find(|k| k.id == id)
}

/// File path, bank and program for an `sf2:` kit id.
pub fn resolve(id: &str) -> Option<(PathBuf, i32, i32)> {
    let (file, bank, program) = parse_id(id)?;
    let path = merged().0.get(file)?.clone();
    path.is_file().then_some((path, bank, program))
}

/// Copy an `.sf2` into the user Soundfonts folder and return the first kit id from that file.
pub fn install(src: &Path) -> Option<String> {
    let name = src.file_name()?.to_str()?;
    if !name.to_ascii_lowercase().ends_with(".sf2") {
        return None;
    }
    let dir = ensure_user_dir()?;
    let dest = dir.join(name);
    if src != dest {
        std::fs::copy(src, &dest).ok()?;
    }
    invalidate_cache();
    kits().into_iter().find(|k| k.file == name).map(|k| k.id)
}

#[cfg(test)]
pub fn set_test_roots(roots: Option<Vec<PathBuf>>, user: Option<PathBuf>) {
    *TEST_ROOTS.lock().unwrap_or_else(|e| e.into_inner()) = roots;
    *TEST_USER.lock().unwrap_or_else(|e| e.into_inner()) = user;
    invalidate_cache();
}

#[cfg(test)]
fn clear_near() {
    EXTRA.lock().unwrap_or_else(|e| e.into_inner()).clear();
    invalidate_cache();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn bundled() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Soundfonts")
    }

    fn write_phdr_sf2(path: &Path, presets: &[(u16, u16, &str)]) {
        let mut phdr = Vec::new();
        for (bank, program, name) in presets {
            let mut rec = [0u8; 38];
            let bytes = name.as_bytes();
            rec[..bytes.len().min(20)].copy_from_slice(&bytes[..bytes.len().min(20)]);
            rec[20..22].copy_from_slice(&program.to_le_bytes());
            rec[22..24].copy_from_slice(&bank.to_le_bytes());
            phdr.extend_from_slice(&rec);
        }
        phdr.extend_from_slice(&[0u8; 38]);
        let mut pdta = Vec::from(*b"pdta");
        pdta.extend_from_slice(b"phdr");
        pdta.extend_from_slice(&(phdr.len() as u32).to_le_bytes());
        pdta.extend_from_slice(&phdr);
        let mut body = Vec::from(*b"sfbk");
        body.extend_from_slice(b"LIST");
        body.extend_from_slice(&(pdta.len() as u32).to_le_bytes());
        body.extend_from_slice(&pdta);
        let mut file = Vec::from(*b"RIFF");
        file.extend_from_slice(&(body.len() as u32).to_le_bytes());
        file.extend_from_slice(&body);
        let mut out = std::fs::File::create(path).unwrap();
        out.write_all(&file).unwrap();
    }

    #[test]
    fn catalog_lists_the_soundfonts_folder() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_test_roots(None, None);
        let kits = kits();
        assert!(!kits.is_empty(), "Soundfonts folder should be found");
        assert!(kits.iter().any(|k| k.file == "Standard.sf2" && k.bank == 120 && k.program == 0));
        assert!(kits.iter().any(|k| k.file == "SoniNeko_Drum_Soundfont.sf2" && k.program == 0));
        assert!(kits.iter().any(|k| k.file == "SoniNeko_Drum_Soundfont.sf2" && k.program == 8));
        assert!(kits.iter().all(|k| k.file != "HipHop-1.sf2" && k.file != "HipHop-2.sf2"));
        let id = "sf2:Standard.sf2:120:0";
        let found = find(id).expect("Standard kit");
        assert_eq!(found.name, "Standard");
        let (path, bank, program) = resolve(id).expect("Standard path");
        assert!(path.ends_with("Standard.sf2"));
        assert_eq!((bank, program), (120, 0));
    }

    #[test]
    fn parse_id_keeps_spaces_in_the_file_name() {
        assert_eq!(parse_id("sf2:Standard 2.sf2:120:1"), Some(("Standard 2.sf2", 120, 1)));
        assert_eq!(parse_id("sf2:AVL Black Pearl.sf2:0:0"), Some(("AVL Black Pearl.sf2", 0, 0)));
    }

    #[test]
    fn user_folder_kit_appears_beside_the_bundled_folder() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("jdrummer-sf2-{}", std::process::id()));
        let user = tmp.join("user");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::copy(bundled().join("Standard.sf2"), user.join("Custom Kit.sf2")).unwrap();
        set_test_roots(Some(vec![bundled(), user.clone()]), Some(user.clone()));
        let kits = kits();
        assert!(kits.iter().any(|k| k.file == "Standard.sf2"));
        assert!(kits.iter().any(|k| k.file == "Custom Kit.sf2"));
        let (path, _, _) = resolve("sf2:Custom Kit.sf2:120:0").expect("custom kit path");
        assert_eq!(path, user.join("Custom Kit.sf2"));
        set_test_roots(None, None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn multi_preset_font_lists_only_drum_banks() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("jdrummer-gm-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        write_phdr_sf2(&tmp.join("General.sf2"), &[(0, 0, "Piano"), (128, 0, "Standard Kit"), (120, 8, "Room Kit")]);
        set_test_roots(Some(vec![tmp.clone()]), Some(tmp.clone()));
        let kits = kits();
        assert!(kits.iter().any(|k| k.bank == 128 && k.name.contains("Standard Kit")));
        assert!(kits.iter().any(|k| k.bank == 120 && k.name.contains("Room Kit")));
        assert!(kits.iter().all(|k| k.bank != 0));
        set_test_roots(None, None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn install_copies_into_the_user_folder() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("jdrummer-install-{}", std::process::id()));
        let user = tmp.join("user");
        std::fs::create_dir_all(&tmp).unwrap();
        set_test_roots(Some(vec![user.clone()]), Some(user.clone()));
        let id = install(&bundled().join("Standard.sf2")).expect("installed kit");
        assert_eq!(id, "sf2:Standard.sf2:120:0");
        let (path, bank, program) = resolve(&id).expect("installed path");
        assert_eq!(path, user.join("Standard.sf2"));
        assert_eq!((bank, program), (120, 0));
        set_test_roots(None, None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bundle_resources_are_found_from_the_plugin_binary() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_near();
        let tmp = std::env::temp_dir().join(format!("jdrummer-bundle-{}", std::process::id()));
        let plugin = tmp.join("Something.vst3/Contents/x86_64-linux/jdrummer.so");
        let fonts = tmp.join("Something.vst3/Contents/Resources/Soundfonts");
        let user = tmp.join("user");
        std::fs::create_dir_all(plugin.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&fonts).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(&plugin, []).unwrap();
        std::fs::copy(bundled().join("Standard.sf2"), fonts.join("Bundle Kit.sf2")).unwrap();
        std::fs::copy(bundled().join("Standard.sf2"), user.join("Custom Kit.sf2")).unwrap();
        set_test_roots(None, Some(user.clone()));
        consider_near(&plugin);
        let kits = kits();
        assert!(kits.iter().any(|k| k.file == "Bundle Kit.sf2"), "bundled kit should be found from the plug-in path");
        assert!(kits.iter().any(|k| k.file == "Custom Kit.sf2"), "user-folder kit should appear beside the bundled kits");
        let (path, _, _) = resolve("sf2:Bundle Kit.sf2:120:0").expect("bundle kit path");
        assert_eq!(path, fonts.join("Bundle Kit.sf2"));
        let (path, _, _) = resolve("sf2:Custom Kit.sf2:120:0").expect("custom kit path");
        assert_eq!(path, user.join("Custom Kit.sf2"));
        set_test_roots(None, None);
        clear_near();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn user_dir_uses_the_platform_data_folder() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_test_roots(None, None);
        let dir = user_dir().expect("user Soundfonts folder");
        assert!(dir.ends_with("jdrummer/Soundfonts") || dir.ends_with("jdrummer\\Soundfonts"));
        if cfg!(windows) {
            let local = std::env::var_os("LOCALAPPDATA").or_else(|| {
                std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("AppData/Local").into_os_string())
            });
            if let Some(local) = local {
                assert!(dir.starts_with(PathBuf::from(local)));
            }
        } else if cfg!(target_os = "macos") {
            assert!(dir.to_string_lossy().contains("Library/Application Support/jdrummer/Soundfonts"));
        } else if std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).is_none() {
            assert!(dir.to_string_lossy().contains(".local/share/jdrummer/Soundfonts"));
        }
    }
}
