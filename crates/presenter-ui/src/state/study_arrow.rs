//! The small arrow the routes of the study map are made of (#1221), as MapLibre
//! takes a picture it may colour: a signed distance field. Pure; the map gets it
//! in `pages/study/era_map.rs`.

/// The side of the picture, in its own points; the map shows two of them on one
/// of the screen.
pub const SIDE: u32 = 22;
/// How far from the edge of the shape the field tells, and where the edge is:
/// MapLibre's own numbers. A halo counts in these points too: one of 0.8 is 0.4
/// on the screen.
const REACH: f64 = 8.0;
const EDGE: f64 = 0.75;
/// It points to the right, the way MapLibre turns a picture along a line.
const SHAPE: [[f64; 2]; 4] = [[18.5, 11.0], [4.0, 3.5], [7.5, 11.0], [4.0, 18.5]];
/// How much its corners are rounded.
const ROUND: f64 = 1.0;

/// The points of the picture, four bytes each; the field is in the fourth.
pub fn picture() -> Vec<u8> {
    let middle = |at: u32| f64::from(at) + 0.5;
    let points = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| [middle(x), middle(y)]));
    points
        .flat_map(|point| {
            let field = EDGE - (outside(point) - ROUND) / REACH;
            [255, 255, 255, (field.clamp(0.0, 1.0) * 255.0).round() as u8]
        })
        .collect()
}

/// How far a point is from the edge of the shape, below 0 inside it.
fn outside([x, y]: [f64; 2]) -> f64 {
    let mut inside = false;
    let mut near = f64::INFINITY;
    for (at, a) in SHAPE.iter().enumerate() {
        let b = SHAPE[(at + 1) % SHAPE.len()];
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let along = ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy);
        let along = along.clamp(0.0, 1.0);
        near = near.min((x - a[0] - dx * along).hypot(y - a[1] - dy * along));
        if (a[1] > y) != (b[1] > y) && x < a[0] + dx * (y - a[1]) / dy {
            inside = !inside;
        }
    }
    if inside {
        -near
    } else {
        near
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The edge of a shape in MapLibre's field.
    const DRAWN: u8 = 192;

    #[test]
    fn the_arrow_points_to_the_right_and_keeps_clear_of_its_border() {
        let picture = picture();
        let at = |x: u32, y: u32| picture[((y * SIDE + x) * 4 + 3) as usize];

        assert_eq!(picture.len(), (SIDE * SIDE * 4) as usize);
        assert!(at(17, 11) > DRAWN, "its point");
        assert!(at(17, 5) < DRAWN && at(17, 16) < DRAWN, "beside its point");
        assert!(at(5, 4) > DRAWN && at(5, 17) > DRAWN, "its two ends");
        assert!(at(4, 11) < DRAWN, "the notch at its back");
        for edge in 0..SIDE {
            for border in [
                at(edge, 0),
                at(edge, SIDE - 1),
                at(0, edge),
                at(SIDE - 1, edge),
            ] {
                assert!(border < DRAWN, "cut off at {edge}");
            }
        }
    }

    #[test]
    fn it_is_the_same_above_and_below() {
        let picture = picture();
        let row = |y: u32| {
            let from = (y * SIDE * 4) as usize;
            &picture[from..from + (SIDE * 4) as usize]
        };

        for y in 0..SIDE / 2 {
            assert_eq!(row(y), row(SIDE - 1 - y), "row {y}");
        }
    }
}
