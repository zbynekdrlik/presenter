//! What the bytes of a font say of it: its family, how bold it is and whether it
//! is slanted (#778, #830).

use presenter_kit::Refusal;
use read_fonts::tables::head::MacStyle;
use read_fonts::tables::os2::SelectionFlags;
use read_fonts::types::NameId;
use read_fonts::{FontRef, TableProvider};

use super::weight::{
    resolve_weight, style_says_italic, weight_from_style_name, FaceWeight, StyleNames,
    WeightKeyword,
};

/// The ending of its file by its first four bytes: what a browser says of a file
/// may be wrong. `None` for what no page can take as a font, a collection
/// (`ttcf`), and for `woff` and `woff2`, whose names are not read here.
pub(super) fn ending_of(bytes: &[u8]) -> Option<&'static str> {
    match bytes.first_chunk()? {
        [0x00, 0x01, 0x00, 0x00] | b"true" => Some("ttf"),
        b"OTTO" => Some("otf"),
        _ => None,
    }
}

/// A face's parsed metadata: the family name shown in the picker + the weight
/// and italic flag used to build the `@font-face` rule and limit the editor's
/// weight options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FontMeta {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    /// The face's own style label (#830): name 17, else name 2 ("Light",
    /// "Black Italic"). Shown in the editor's weight picker.
    pub style_name: Option<String>,
    /// The weight word the style names carry (#830), if any.
    pub keyword: Option<WeightKeyword>,
    /// `weight` came from `keyword`, not from the OS/2 table (#830).
    pub weight_from_style: bool,
}

impl FontMeta {
    /// This face's input to the family-level weight rule (#830).
    pub(super) fn face_weight(&self) -> FaceWeight {
        FaceWeight {
            weight: self.weight,
            keyword: self.keyword,
            from_style: self.weight_from_style,
        }
    }
}

/// Parse family / weight / italic from a raw ttf/otf byte buffer; `filename` is
/// the uploaded file's name (the last place a style is looked for).
///
/// - Family: the typographic family (name 16), falling back to the legacy
///   family (name 1).
/// - Weight: `OS/2.usWeightClass`, clamped into 1..=1000. When it is the
///   default 400, or there is no `OS/2` table, the style name decides (#830,
///   see [`weight::weight_from_style_name`]).
/// - Italic: the `OS/2` `fsSelection` italic or oblique bit (`head.macStyle`
///   when there is no `OS/2` table), or a style name saying Italic/Oblique.
pub(super) fn parse_font_metadata(bytes: &[u8], filename: &str) -> Result<FontMeta, Refusal> {
    let font = FontRef::new(bytes).map_err(|_| Refusal::unfit("Súbor písma sa nedá prečítať"))?;
    let family =
        pick_family(&font).ok_or_else(|| Refusal::unfit("Písmo nemá v súbore svoj názov"))?;
    let typographic_subfamily = name_record(&font, NameId::TYPOGRAPHIC_SUBFAMILY_NAME);
    let subfamily = name_record(&font, NameId::SUBFAMILY_NAME);
    let full_name = name_record(&font, NameId::FULL_NAME);
    let names = StyleNames {
        family: &family,
        typographic_subfamily: typographic_subfamily.as_deref(),
        subfamily: subfamily.as_deref(),
        full_name: full_name.as_deref(),
        filename: Some(filename),
    };
    let keyword = weight_from_style_name(&names);
    let os2_weight = font
        .os2()
        .ok()
        .map(|os2| os2.us_weight_class().clamp(1, 1000));
    let (weight, weight_from_style) = resolve_weight(os2_weight, keyword);
    let flagged_italic = match font.os2() {
        Ok(os2) => os2
            .fs_selection()
            .intersects(SelectionFlags::ITALIC | SelectionFlags::OBLIQUE),
        Err(_) => font
            .head()
            .map(|head| head.mac_style().contains(MacStyle::ITALIC))
            .unwrap_or(false),
    };
    let italic = flagged_italic || style_says_italic(&names);
    let style_name = names.display();
    Ok(FontMeta {
        family,
        weight,
        italic,
        style_name,
        keyword,
        weight_from_style,
    })
}

/// Preferred family name: typographic family (16) → legacy family (1), first
/// non-empty Unicode/Windows name record.
fn pick_family(font: &FontRef) -> Option<String> {
    name_record(font, NameId::TYPOGRAPHIC_FAMILY_NAME)
        .or_else(|| name_record(font, NameId::FAMILY_NAME))
}

/// First non-empty name-table string for `want`. Iterates the `name` table's
/// records, keeping only Unicode (platform 0) / Windows (platform 3) records —
/// the UTF-16 strings `read-fonts` decodes via `NameString`'s `Display` impl.
fn name_record(font: &FontRef, want: NameId) -> Option<String> {
    let name = font.name().ok()?;
    let data = name.string_data();
    for record in name.name_record() {
        if record.name_id() != want || !matches!(record.platform_id(), 0 | 3) {
            continue;
        }
        let Ok(decoded) = record.string(data) else {
            continue;
        };
        let s = decoded.to_string();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::browser_check::check_browser_loadable;
    use crate::fonts::test_fonts::{
        mislabelled, with_names, with_os2_italic, with_os2_weight, FULL_NAME, GRUPPO_TTF, SUBFAMILY,
    };

    #[test]
    fn a_font_is_known_by_its_first_bytes() {
        assert_eq!(ending_of(&[0x00, 0x01, 0x00, 0x00, 0, 0]), Some("ttf"));
        assert_eq!(ending_of(b"true...."), Some("ttf"));
        assert_eq!(ending_of(b"OTTO...."), Some("otf"));
        let others = ["ttcf....", "wOFF....", "wOF2....", "not a font", "OT", ""];
        for other in others {
            assert_eq!(ending_of(other.as_bytes()), None, "{other}");
        }
    }

    #[test]
    fn parse_font_metadata_reads_the_ofl_fixture() {
        let meta = parse_font_metadata(GRUPPO_TTF, "Gruppo-Regular.ttf").expect("fixture parses");
        assert_eq!(meta.family, "Gruppo", "fixture family parsed: {meta:?}");
        assert_eq!(meta.weight, 400, "OS/2 400 + style Regular: {meta:?}");
        assert_eq!(meta.style_name.as_deref(), Some("Regular"));
        assert!(
            !meta.family.trim().is_empty(),
            "fixture has a family name: {meta:?}"
        );
        assert!(
            (1..=1000).contains(&meta.weight),
            "weight in range: {}",
            meta.weight
        );
    }

    #[test]
    fn parse_font_metadata_rejects_non_font_bytes() {
        assert!(parse_font_metadata(b"this is definitely not a font", "x.ttf").is_err());
    }

    #[test]
    fn parse_font_metadata_reads_the_weight_from_a_mislabelled_style_name() {
        for (style, weight) in [
            ("Light", 300),
            ("XBold", 800),
            ("Heavy", 900),
            ("Black", 900),
        ] {
            let meta = parse_font_metadata(&mislabelled("Parse830", style), "upload.ttf")
                .expect("derived face parses");
            assert_eq!(meta.family, "Parse830", "{style}");
            assert_eq!(meta.weight, weight, "{style}");
            assert_eq!(meta.style_name.as_deref(), Some(style));
        }
    }

    #[test]
    fn parse_font_metadata_leaves_an_os2_correct_face_alone() {
        let bytes = with_os2_weight(&mislabelled("Parse830", "Black"), 300);
        let meta = parse_font_metadata(&bytes, "Parse830-Black.ttf").unwrap();
        assert_eq!(meta.weight, 300, "a non-default OS/2 weight is trusted");
    }

    #[test]
    fn parse_font_metadata_falls_back_to_the_full_name_then_the_filename() {
        let full = with_names(
            GRUPPO_TTF,
            &[(SUBFAMILY, "Italic"), (FULL_NAME, "Gruppo Light Italic")],
        );
        assert_eq!(
            parse_font_metadata(&full, "upload.ttf").unwrap().weight,
            300
        );
        let plain = with_names(
            GRUPPO_TTF,
            &[(SUBFAMILY, "Italic"), (FULL_NAME, "Gruppo Italic")],
        );
        assert_eq!(
            parse_font_metadata(&plain, "Gruppo-Heavy-Italic.ttf")
                .unwrap()
                .weight,
            900
        );
        assert_eq!(
            parse_font_metadata(&plain, "upload.ttf").unwrap().weight,
            400
        );
    }

    #[test]
    fn parse_font_metadata_reads_italic_from_the_flags_or_the_style_name() {
        let flagged = with_os2_italic(&mislabelled("Parse830", "Black Italic"));
        let meta = parse_font_metadata(&flagged, "x.ttf").unwrap();
        assert!(meta.italic, "fsSelection italic: {meta:?}");
        assert_eq!(meta.weight, 900);
        // The name says Italic while the flags do not: still an italic face.
        let named = with_names(GRUPPO_TTF, &[(SUBFAMILY, "Italic")]);
        assert!(parse_font_metadata(&named, "x.ttf").unwrap().italic);
        assert!(!parse_font_metadata(GRUPPO_TTF, "x.ttf").unwrap().italic);
    }

    #[test]
    fn derived_faces_stay_browser_loadable() {
        // The fixture surgery must not add an OTS defect of its own.
        let face = with_os2_italic(&with_os2_weight(
            &mislabelled("Parse830", "Black Italic"),
            400,
        ));
        assert_eq!(check_browser_loadable(&face), Ok(()));
    }
}
