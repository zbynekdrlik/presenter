//! Text taken out of a web page: the NLT's, Drive's titles, the captions of
//! photos, the modules of the Bible.

/// The signs that a page writes as `&…;`: by number (`&#8217;`, `&#x201C;`) and the
/// common ones by name. Anything else is left as written.
pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest
            .find(';')
            .filter(|semi| *semi <= 10)
            .and_then(|semi| decode_entity(&rest[1..semi]).map(|ch| (ch, semi)));
        match decoded {
            Some((ch, semi)) => {
                out.push(ch);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse::<u32>().ok()?,
        };
        return char::from_u32(code);
    }
    let ch = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "hellip" => '\u{2026}',
        _ => return None,
    };
    Some(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_is_decoded_once_and_what_is_none_stays() {
        assert_eq!(
            decode_entities(
                "God&#8217;s &amp; &quot;x&quot; &#x201C;y&#x201D; &ldquo;z&rdquo; 5 &lt; 6 \
                 &unknown; & done"
            ),
            "God’s & \"x\" “y” “z” 5 < 6 &unknown; & done"
        );
        assert_eq!(decode_entities("a&nbsp;b &amp;lt;"), "a\u{a0}b &lt;");
        assert_eq!(decode_entities("R&D & x"), "R&D & x");
    }
}
