//! The lines of the routes on the study map, and where the km of each stand
//! (#1219). Pure geometry; its tests go through `scene_data` of
//! `study_place_story.rs`, with the routes that went wrong.

/// `[lon, lat]`, and on the screen both in degrees of the Mercator projection,
/// where a line that is straight on the map is straight.
type Point = [f64; 2];

/// What has to be free around a line and its number, as a part of its length.
const CLEAR: f64 = 0.12;
/// Nearer to another line than this a number reads as the number of that one.
const TOO_NEAR: f64 = 0.06;
/// How far the middle of an arc is from the straight line, as a part of it: a
/// flat arc, and a round one where that is not enough.
const BOWS: [f64; 2] = [0.18, 0.3];
const ARC_STEPS: usize = 24;

/// The line between two neighbouring stops. There, back and there again is one
/// way with one number.
pub struct Way {
    pub ends: [Point; 2],
    pub line: Vec<Point>,
    /// The place of its km, the middle of the line; none where they would
    /// stand on another line.
    pub number: Option<Point>,
}

/// The ways of all routes of a map, each route given by its stops. A way is
/// straight, unless it runs over another one or a stop: then it is an arc.
pub fn ways(routes: &[Vec<Point>]) -> Vec<Way> {
    let mut pairs: Vec<[Point; 2]> = Vec::new();
    for leg in routes.iter().flat_map(|stops| stops.windows(2)) {
        let (from, to) = (leg[0], leg[1]);
        if from != to && !pairs.contains(&[from, to]) && !pairs.contains(&[to, from]) {
            pairs.push([from, to]);
        }
    }
    let stops: Vec<Point> = routes.iter().flatten().copied().map(on_screen).collect();
    let mut straight: Vec<(usize, Drawn)> = pairs
        .iter()
        .map(|ends| Drawn::new(ends.map(on_screen), 0.0))
        .enumerate()
        .collect();
    // The long ones go round the short ones.
    straight.sort_by(|(_, a), (_, b)| a.length.total_cmp(&b.length));
    let mut drawn: Vec<(usize, Drawn)> = Vec::new();
    for (at, line) in straight {
        let free = freest(line, &stops, &drawn);
        drawn.push((at, free));
    }
    drawn.sort_by_key(|(at, _)| *at);
    drawn
        .iter()
        .zip(&pairs)
        .map(|((at, own), ends)| {
            let alone = drawn.iter().all(|(other, line)| {
                other == at || line.distance(own.middle) >= TOO_NEAR * own.length
            });
            let inner = own.points[1..own.points.len() - 1].iter();
            Way {
                ends: *ends,
                line: std::iter::once(ends[0])
                    .chain(inner.copied().map(on_earth))
                    .chain([ends[1]])
                    .collect(),
                number: alone.then(|| on_earth(own.middle)),
            }
        })
        .collect()
}

/// A line on the screen.
struct Drawn {
    ends: [Point; 2],
    points: Vec<Point>,
    middle: Point,
    /// Of the straight line between its ends.
    length: f64,
}

impl Drawn {
    fn new(ends: [Point; 2], bow: f64) -> Self {
        let [from, to] = ends;
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let at = |along: f64| {
            let off = 4.0 * along * (1.0 - along) * bow;
            [
                from[0] + dx * along - dy * off,
                from[1] + dy * along + dx * off,
            ]
        };
        let steps = if bow == 0.0 { 1 } else { ARC_STEPS };
        Self {
            ends,
            points: (0..=steps)
                .map(|step| at(step as f64 / steps as f64))
                .collect(),
            middle: at(0.5),
            length: dx.hypot(dy),
        }
    }

    fn distance(&self, point: Point) -> f64 {
        self.points
            .windows(2)
            .map(|part| {
                let along = along([part[0], part[1]], point).clamp(0.0, 1.0);
                let [x, y] = [0, 1].map(|i| part[0][i] + (part[1][i] - part[0][i]) * along);
                (point[0] - x).hypot(point[1] - y)
            })
            .fold(f64::INFINITY, f64::min)
    }
}

/// How far along a line a point lies: 0 at its start, 1 at its end.
fn along([from, to]: [Point; 2], point: Point) -> f64 {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    ((point[0] - from[0]) * dx + (point[1] - from[1]) * dy) / (dx * dx + dy * dy)
}

/// The straight line if there is room for it, else the arc with the most.
fn freest(straight: Drawn, stops: &[Point], drawn: &[(usize, Drawn)]) -> Drawn {
    let ends = straight.ends;
    // What the line must not run over. Near its ends nothing can be avoided.
    let marks: Vec<Point> = stops
        .iter()
        .copied()
        .chain(drawn.iter().map(|(_, other)| other.middle))
        .filter(|mark| (0.05..0.95).contains(&along(ends, *mark)))
        .collect();
    let room = |line: &Drawn| {
        let over = marks.iter().map(|mark| line.distance(*mark));
        let number = drawn.iter().map(|(_, other)| other.distance(line.middle));
        over.chain(number).fold(f64::INFINITY, f64::min) / line.length
    };
    let mut most = room(&straight);
    let mut best = straight;
    for bow in BOWS {
        if most >= CLEAR {
            break;
        }
        for line in [Drawn::new(ends, bow), Drawn::new(ends, -bow)] {
            let free = room(&line);
            if free > most {
                (best, most) = (line, free);
            }
        }
    }
    best
}

fn on_screen([lon, lat]: Point) -> Point {
    let half = std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0;
    [lon, half.tan().ln().to_degrees()]
}

fn on_earth([x, y]: Point) -> Point {
    let half = y.to_radians().exp().atan();
    [x, (2.0 * half - std::f64::consts::FRAC_PI_2).to_degrees()]
}
