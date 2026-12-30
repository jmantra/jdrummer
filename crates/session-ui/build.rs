//! Embeds the Grooves MIDI library in the plug-in.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("../../Grooves");
    println!("cargo:rerun-if-changed={}", root.display());

    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort();

    let mut out = String::from("pub static GROOVE_FILES: &[GrooveFile] = &[\n");
    for (id, genre, name, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        out.push_str(&format!(
            "    GrooveFile {{ id: {id:?}, genre: {genre:?}, name: {name:?}, bytes: include_bytes!({path:?}) }},\n",
            path = path.display().to_string()
        ));
    }
    out.push_str("];\n");

    let dest = PathBuf::from(env::var("OUT_DIR").unwrap()).join("groove_catalog.rs");
    fs::write(dest, out).unwrap();
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String, String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, out);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("mid") {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap();
        let genre = rel.parent().and_then(|p| p.to_str()).unwrap_or("").replace('\\', "/");
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("groove").to_string();
        let id = format!("{genre}/{name}");
        out.push((id, genre, name, path));
    }
}
