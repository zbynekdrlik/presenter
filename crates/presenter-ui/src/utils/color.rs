/// Compute WCAG relative luminance from a hex color string.
/// Returns a value between 0.0 (black) and 1.0 (white).
fn luminance(hex: &str) -> f64 {
    let hex = hex.trim_start_matches('#');
    if hex.len() < 6 {
        return 0.0;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(0) as f64 / 255.0;
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(0) as f64 / 255.0;
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(0) as f64 / 255.0;
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Returns "#000000" for light backgrounds, "#ffffff" for dark backgrounds.
pub fn text_color_for_bg(hex: &str) -> &'static str {
    if luminance(hex) > 0.4 {
        "#000000"
    } else {
        "#ffffff"
    }
}

/// Build inline style for a group pill: solid background + contrast text.
pub fn group_pill_style(bg_color: &str) -> String {
    let text = text_color_for_bg(bg_color);
    format!("background:{bg_color};color:{text};")
}

/// How bright the colour of a part is as a text and as the ground under it. One
/// brightness for all of them: any two parts are read as easily, whatever
/// colours somebody picked for them.
const TONE: f64 = 0.47;
const DEEP: f64 = 0.031;

/// Red says only "it is on the wall". A part somebody made red gets the nearer
/// of these hues next to it, rose or coral (in sixths of the circle).
const ROSE: f64 = 340.0 / 60.0;
const CORAL: f64 = 14.0 / 60.0;

/// The colour of a part of the song for the operator's page, `--tone` for its
/// name and its piece of the map and `--deep` for the ground under the name.
/// `None` when it is no colour.
pub fn part_style(hex: &str) -> Option<String> {
    let color = Rgb::parse(hex)?;
    let tone = color.with_brightness(TONE, 1.0);
    let deep = color.with_brightness(DEEP, 0.55);
    Some(format!("--tone:{};--deep:{};", tone.hex(), deep.hex()))
}

fn beside_red(hue: f64) -> f64 {
    let from_rose = (hue - ROSE).rem_euclid(6.0);
    let to_coral = (CORAL - hue).rem_euclid(6.0);
    if from_rose + to_coral > 3.0 {
        hue
    } else if from_rose < to_coral {
        ROSE
    } else {
        CORAL
    }
}

#[derive(Debug, Clone, Copy)]
struct Rgb([f64; 3]);

impl Rgb {
    fn parse(hex: &str) -> Option<Self> {
        let digits = hex.strip_prefix('#')?;
        if digits.len() != 6 || !digits.is_ascii() {
            return None;
        }
        let part = |at: usize| {
            let value = u8::from_str_radix(&digits[at..at + 2], 16).ok()?;
            Some(f64::from(value) / 255.0)
        };
        Some(Self([part(0)?, part(2)?, part(4)?]))
    }

    fn hex(self) -> String {
        let [r, g, b] = self.0.map(|part| (part * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// Relative luminance as WCAG counts it.
    fn brightness(self) -> f64 {
        let [r, g, b] = self.0.map(|part| {
            if part <= 0.040_45 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// The same hue at another brightness, with `keep` of its saturation.
    fn with_brightness(self, brightness: f64, keep: f64) -> Self {
        let (hue, saturation) = self.hue_and_saturation();
        let hue = beside_red(hue);
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let middle = f64::midpoint(low, high);
            if Self::of(hue, saturation * keep, middle).brightness() < brightness {
                low = middle;
            } else {
                high = middle;
            }
        }
        Self::of(hue, saturation * keep, high)
    }

    /// The hue in sixths of the circle, and the saturation, as HSL has them.
    fn hue_and_saturation(self) -> (f64, f64) {
        let [r, g, b] = self.0;
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let spread = most - least;
        if spread < f64::EPSILON {
            return (0.0, 0.0);
        }
        let hue = if most == r {
            ((g - b) / spread).rem_euclid(6.0)
        } else if most == g {
            (b - r) / spread + 2.0
        } else {
            (r - g) / spread + 4.0
        };
        let from_grey = 1.0 - (most + least - 1.0).abs();
        (hue, spread / from_grey)
    }

    fn of(hue: f64, saturation: f64, lightness: f64) -> Self {
        let spread = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let between = spread * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
        let parts = match hue as u8 {
            0 => [spread, between, 0.0],
            1 => [between, spread, 0.0],
            2 => [0.0, spread, between],
            3 => [0.0, between, spread],
            4 => [between, 0.0, spread],
            _ => [spread, 0.0, between],
        };
        let least = lightness - spread / 2.0;
        Self(parts.map(|part| (part + least).clamp(0.0, 1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_background_gets_white_text() {
        assert_eq!(text_color_for_bg("#2E2E8F"), "#ffffff");
        assert_eq!(text_color_for_bg("#1A1A1A"), "#ffffff");
        assert_eq!(text_color_for_bg("#8B1A1A"), "#ffffff");
    }

    #[test]
    fn light_background_gets_black_text() {
        assert_eq!(text_color_for_bg("#F0E020"), "#000000");
        assert_eq!(text_color_for_bg("#E89B7A"), "#000000");
        assert_eq!(text_color_for_bg("#6FE020"), "#000000");
    }

    #[test]
    fn medium_backgrounds() {
        assert_eq!(text_color_for_bg("#E08A3C"), "#000000");
        assert_eq!(text_color_for_bg("#3CB371"), "#000000");
        assert_eq!(text_color_for_bg("#9A9A9A"), "#000000");
    }

    #[test]
    fn group_pill_style_format() {
        let style = group_pill_style("#E02020");
        assert_eq!(style, "background:#E02020;color:#ffffff;");
    }

    #[test]
    fn invalid_hex_defaults_dark() {
        assert_eq!(text_color_for_bg(""), "#ffffff");
        assert_eq!(text_color_for_bg("xyz"), "#ffffff");
    }

    #[test]
    fn every_part_is_read_as_easily_whatever_its_colour() {
        for color in [
            "#2E2E8F", "#1A1A1A", "#8B1A1A", "#F0E020", "#E89B7A", "#6FE020", "#9A9A9A", "#000000",
            "#ffffff", "#00FF00", "#0000ff",
        ] {
            let style = part_style(color).unwrap();
            let colors: Vec<_> = style
                .split(';')
                .filter_map(|rule| rule.split_once(':'))
                .map(|(_, hex)| Rgb::parse(hex).unwrap().brightness())
                .collect();
            let [tone, deep] = colors[..] else {
                panic!("two colours, got {style}");
            };
            assert!(
                (tone - TONE).abs() < 0.02,
                "{color}: tone {tone} in {style}"
            );
            assert!(
                (deep - DEEP).abs() < 0.01,
                "{color}: deep {deep} in {style}"
            );
            assert!((tone + 0.05) / (deep + 0.05) > 5.5, "{color}: {style}");
        }
    }

    #[test]
    fn a_part_keeps_its_hue() {
        let (hue, _) = Rgb::parse("#3CB371").unwrap().hue_and_saturation();
        let tone = Rgb::parse("#3CB371").unwrap().with_brightness(TONE, 1.0);
        let (seen, _) = tone.hue_and_saturation();
        assert!((hue - seen).abs() < 0.01, "{hue} {seen}");
    }

    #[test]
    fn no_part_is_red_like_the_slide_on_the_wall() {
        for (color, beside) in [
            ("#E02020", CORAL),
            ("#F1948A", CORAL),
            ("#8B1E2C", ROSE),
            ("#ff0044", ROSE),
        ] {
            let tone = Rgb::parse(color).unwrap().with_brightness(TONE, 1.0);
            let (hue, _) = tone.hue_and_saturation();
            assert!((hue - beside).abs() < 0.03, "{color}: {hue}");
        }
        for hue in [CORAL + 0.01, 1.0, 3.0, ROSE - 0.01] {
            assert_eq!(beside_red(hue), hue);
        }
    }

    #[test]
    fn what_is_no_colour_gives_none() {
        for text in ["", "red", "#12345", "#12345g", "123456", "#čččč"] {
            assert_eq!(part_style(text), None, "{text}");
        }
    }
}
