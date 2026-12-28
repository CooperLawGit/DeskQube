use pinyin::ToPinyin;
use std::{collections::HashMap, env, fs, path::PathBuf};

// A 64-bit mask skips unmapped code points. Only populated slots need a syllable ID.
fn pinyin_table() {
    let mut masks = Vec::new();
    let mut offsets = Vec::new();
    let mut ids = Vec::new();
    let mut words = Vec::new();
    let mut unique = HashMap::new();
    for c in char::MIN..=char::MAX {
        let Some(py) = c.to_pinyin() else { continue };
        let page = c as usize / 64;
        if page >= masks.len() {
            masks.resize(page + 1, 0u64);
            offsets.resize(page + 1, u16::try_from(ids.len()).unwrap());
        }
        masks[page] |= 1 << (c as usize % 64);
        let id = unique.entry(py.plain()).or_insert_with(|| {
            assert!(py.plain().starts_with(|ch: char| ch.is_ascii_alphabetic()));
            words.push(py.plain());
            u16::try_from(words.len() - 1).unwrap()
        });
        ids.push(*id);
    }
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("syllables.rs");
    fs::write(path, format!(
        "static MASKS: &[u64] = &{masks:?};\nstatic OFFSETS: &[u16] = &{offsets:?};\nstatic IDS: &[u16] = &{ids:?};\nstatic WORDS: &[&str] = &{words:?};"
    )).unwrap();
}

fn main() {
    pinyin_table();
    println!("cargo:rerun-if-changed=widget.manifest");
    println!("cargo:rerun-if-changed=assets/DeskQube.ico");
    println!("cargo:rerun-if-changed=THIRD-PARTY-NOTICES.txt");
    println!("cargo:rerun-if-changed=widget.rc");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = format!("DESKQUBE_VERSION_NUM={},0", version.replace('.', ","));
    let text = format!("DESKQUBE_VERSION_STR=\"{version}\"");
    embed_resource::compile("widget.rc", [numbers, text])
        .manifest_required()
        .unwrap();
}
