//! #1052: `presenter_core::bible::kjv_numbering::KJV_TITLED_PSALMS` is the
//! KJV's own list: the psalms whose USFM carries a `\d` title line.

use std::io::{Cursor, Read};

use presenter_core::bible::kjv_numbering::KJV_TITLED_PSALMS;

const BUNDLED_KJV: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../data/bibles/kjv.usfm.zip"
);

fn psalms_usfm() -> String {
    let bytes = std::fs::read(BUNDLED_KJV).expect("bundled KJV");
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).expect("entry");
        let mut text = String::new();
        if file.read_to_string(&mut text).is_ok()
            && text
                .lines()
                .any(|line| line.trim() == "\\id PSA" || line.starts_with("\\id PSA "))
        {
            return text;
        }
    }
    panic!("no Psalms in the bundled KJV");
}

#[test]
fn the_titled_psalms_are_the_kjvs() {
    let mut chapter = 0u16;
    let mut titled = Vec::new();
    for line in psalms_usfm().lines() {
        if let Some(number) = line.strip_prefix("\\c ") {
            chapter = number.trim().parse().expect("chapter number");
        } else if line.starts_with("\\d") && chapter > 0 && titled.last() != Some(&chapter) {
            titled.push(chapter);
        }
    }
    assert_eq!(titled, KJV_TITLED_PSALMS.to_vec());
}
