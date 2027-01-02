//! Where the texts of the study map stand (#1221), as MapLibre's
//! `text-variable-anchor-offset` takes it: the sides to try, each with how far
//! the text is from its point, in letters. Pure.

use serde_json::{json, Value};

/// A direction on the screen, `[right, down]`, 1 long.
type Toward = [f64; 2];

const SLANT: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// Where a name may stand, the usual side first.
const AROUND: [Toward; 8] = [
    [0.0, 1.0],
    [0.0, -1.0],
    [1.0, 0.0],
    [-1.0, 0.0],
    [SLANT, SLANT],
    [-SLANT, SLANT],
    [SLANT, -SLANT],
    [-SLANT, -SLANT],
];
/// Between a dot and its name, in points of the screen.
const GAP: f64 = 4.5;
/// A letter is so wide, and a line so high, as a part of the size of the text.
const LETTER: f64 = 0.56;
const LINE: f64 = 1.2;
/// MapLibre breaks a longer text.
const LINE_LETTERS: f64 = 10.0;

/// MapLibre's name of a side: the part of the text that is at its point, so
/// "top" is a text below it.
fn anchor([right, down]: Toward) -> String {
    let part = |way: f64, least: f64, ahead: &'static str, back: &'static str| {
        if way.abs() < least {
            ""
        } else if way > 0.0 {
            ahead
        } else {
            back
        }
    };
    // A centred text is wide: below a way that slopes by more than 12 degrees
    // one of its ends would stand on the way.
    let across = part(right, 0.21, "left", "right");
    let upright = part(down, 0.38, "top", "bottom");
    let between = if across.is_empty() || upright.is_empty() {
        ""
    } else {
        "-"
    };
    format!("{upright}{between}{across}")
}

/// The sides of a way for its km, one letter from it.
pub fn km_sides(sides: &[Toward]) -> Value {
    let sides = sides.iter().map(|side| [json!(anchor(*side)), json!(side)]);
    Value::Array(sides.flatten().collect())
}

/// The sides of a dot for its name, those that hide the least of the `ways`
/// from it first. `half` is half the width and the height of the dot, `size`
/// the size of the text, both in points of the screen.
pub fn name_sides(name: &str, size: f64, half: [f64; 2], ways: &[Toward]) -> Value {
    let letters = name.chars().count() as f64 * LETTER;
    let lines = (letters / LINE_LETTERS).ceil().max(1.0);
    let text = [letters.min(LINE_LETTERS) * size, lines * LINE * size];
    let mut sides: Vec<(f64, Toward, [f64; 2])> = AROUND
        .iter()
        .map(|side| {
            let at = [0, 1].map(|i| side[i] * (half[i] + GAP));
            let corner = [0, 1].map(|i| {
                at[i]
                    - match side[i] {
                        ahead if ahead > 0.0 => 0.0,
                        back if back < 0.0 => text[i],
                        _ => text[i] / 2.0,
                    }
            });
            let hidden = ways.iter().map(|way| length_in(*way, corner, text)).sum();
            (hidden, *side, at)
        })
        .collect();
    sides.sort_by(|(a, ..), (b, ..)| a.total_cmp(b));
    let sides = sides
        .into_iter()
        .map(|(_, side, at)| [json!(anchor(side)), json!(at.map(|part| part / size))]);
    Value::Array(sides.flatten().collect())
}

/// How much of a way that starts at 0 lies in a box.
fn length_in(way: Toward, corner: [f64; 2], size: [f64; 2]) -> f64 {
    let (mut from, mut to) = (0.0_f64, f64::INFINITY);
    for i in [0, 1] {
        let (near, far) = (corner[i], corner[i] + size[i]);
        if way[i].abs() < 1e-9 {
            if near > 0.0 || far < 0.0 {
                return 0.0;
            }
            continue;
        }
        let (a, b) = (near / way[i], far / way[i]);
        from = from.max(a.min(b));
        to = to.min(a.max(b));
    }
    (to - from).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOT: [f64; 2] = [9.0, 9.0];

    fn first(name: &str, ways: &[Toward]) -> Value {
        name_sides(name, 12.5, DOT, ways)[0].clone()
    }

    #[test]
    fn a_name_stands_where_no_way_starts() {
        assert_eq!(first("Afék", &[]), "top", "below its dot");
        assert_eq!(first("Samária", &[[0.0, 1.0]]), "bottom");
        assert_eq!(first("Samária", &[[0.0, 1.0], [0.0, -1.0]]), "left");
        // Damascus in 1 Kings 20: three ways to the south and the south-west.
        let ways = [[-0.9, 0.44], [-0.6, 0.8], [-0.1, 0.99]];
        assert_eq!(first("Damask", &ways), "bottom");
    }

    #[test]
    fn every_side_is_there_to_be_tried_at_the_edge_of_its_dot() {
        let sides = name_sides("Jeruzalem", 10.0, [18.0, 14.0], &[[1.0, 0.0]]);
        let sides = sides.as_array().unwrap();

        assert_eq!(sides.len(), 16);
        let at = |name: &str| {
            let found = sides.iter().position(|side| side == name).unwrap();
            sides[found + 1].clone()
        };
        assert_eq!(at("left"), json!([2.25, 0.0]), "a pin is wider than high");
        assert_eq!(at("top"), json!([0.0, 1.85]));
        assert_eq!(sides[14], "left", "the way goes there");
    }

    /// Beersheba to Egypt: with the text centred its end stood on the arrows.
    #[test]
    fn the_km_of_a_slope_stand_by_their_corner() {
        let beside = |degrees: f64| {
            let (right, down) = degrees.to_radians().sin_cos();
            km_sides(&[[right, down]])[0].clone()
        };

        assert_eq!(beside(0.0), "top");
        assert_eq!(beside(8.0), "top");
        assert_eq!(beside(18.0), "top-left");
        assert_eq!(beside(-18.0), "top-right");
        assert_eq!(beside(90.0), "left");
        assert_eq!(beside(162.0), "bottom-left");
        assert_eq!(beside(-90.0), "right");
    }
}
