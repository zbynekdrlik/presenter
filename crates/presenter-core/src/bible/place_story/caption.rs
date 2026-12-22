//! Which photo captions say something to a reader (#1098).

/// The caption worth showing under a photo.
#[must_use]
pub fn photo_caption(raw: &str) -> Option<&str> {
    Some(raw)
}

#[cfg(test)]
mod tests {
    use super::photo_caption;

    // Captions of the photos stored on SNV on 22.12.2026 (Gibeon, Dan, City of David, Capernaum).
    #[test]
    fn a_caption_that_says_what_is_in_the_photo_stays() {
        for caption in [
            "well at El Jib",
            "Tel Dan",
            "Die List der Gibeoniter",
            "Entrance to the Tel Dan Nature Reserve, 1 km in north direction from Kibbutz Dan.",
            "main staircase to Hezekiah's Tunnel המדרגות היורדות",
        ] {
            assert_eq!(photo_caption(caption), Some(caption));
        }
        assert_eq!(photo_caption("  Tel Dan \n"), Some("Tel Dan"));
    }

    #[test]
    fn boilerplate_file_names_and_unreadable_captions_go() {
        for caption in [
            "",
            "  ",
            "This is a photo of a place that is recognized as a heritage site by the Council for Conservation of Heritage Sites in Israel . The site's ID in Wiki Loves Monum",
            "Identifier : fromdantobeershe00newmuoft ( find matches ) Title : \"From Dan to Beersheba\"; or, The Land of promise",
            "* Colonel Wilson, ed.",
            "P1080405",
            "IMG_5895.JPG",
            "DSC 0042",
            "שמורת טבע מקסימה עם 2 מסלולים",
        ] {
            assert_eq!(photo_caption(caption), None, "{caption}");
        }
    }
}
