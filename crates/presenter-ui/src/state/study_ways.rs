//! The ways of the routes on the study map, each in the direction it was gone
//! (#1221), and where its km stand (#1219). Pure geometry; its tests go through
//! `scene_data` of `study_place_story.rs`, with the routes that went wrong.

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

/// The way from one stop to the next. There and back are two ways, each on the
/// right of who goes; the same way gone again is one.
pub struct Way {
    /// Where it starts and where it leads.
    pub ends: [Point; 2],
    pub line: Vec<Point>,
    /// The place of its km; none where they would stand on another way.
    pub km: Option<Beside>,
}

/// A place beside a way.
pub struct Beside {
    /// The middle of the way.
    pub at: Point,
    /// Where from it there is room, the better side first: a direction on the
    /// screen, `[right, down]`, 1 long.
    pub sides: Vec<[f64; 2]>,
}

impl Way {
    /// Where the way goes from one of its ends: a direction on the screen,
    /// `[right, down]`, 1 long.
    pub fn from(&self, stop: Point) -> Option<[f64; 2]> {
        // An arc leaves its end a little aside.
        let near = (self.line.len() / 4).max(1);
        let next = match self.ends {
            [from, _] if from == stop => self.line[near],
            [_, to] if to == stop => self.line[self.line.len() - 1 - near],
            _ => return None,
        };
        let ([x, y], [to_x, to_y]) = (on_screen(stop), on_screen(next));
        let far = apart([x, y], [to_x, to_y]);
        Some([(to_x - x) / far, (y - to_y) / far])
    }
}

/// The ways of all routes of a map, each route given by its stops. A way is
/// straight, unless it runs over another one or a stop or there is one back:
/// then it is an arc.
pub fn ways(routes: &[Vec<Point>]) -> Vec<Way> {
    let mut pairs: Vec<[Point; 2]> = Vec::new();
    for leg in routes.iter().flat_map(|stops| stops.windows(2)) {
        let pair = [leg[0], leg[1]];
        if pair[0] != pair[1] && !pairs.contains(&pair) {
            pairs.push(pair);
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
        let [from, to] = pairs[at];
        let free = freest(line, pairs.contains(&[to, from]), &stops, &drawn);
        drawn.push((at, free));
    }
    drawn.sort_by_key(|(at, _)| *at);
    pairs
        .iter()
        .enumerate()
        .map(|(at, ends)| {
            let own = &drawn[at].1;
            let others = || {
                let apart = drawn.iter().filter(move |(other, _)| *other != at);
                apart.map(|(_, line)| line)
            };
            let alone = others().all(|line| line.distance(own.middle) >= TOO_NEAR * own.length);
            let room = |point: Point| {
                let stops = stops.iter().map(|stop| apart(*stop, point));
                let lines = others().map(|line| line.distance(point));
                stops.chain(lines).fold(f64::INFINITY, f64::min)
            };
            let inner = own.points[1..own.points.len() - 1].iter();
            Way {
                ends: *ends,
                line: std::iter::once(ends[0])
                    .chain(inner.copied().map(on_earth))
                    .chain([ends[1]])
                    .collect(),
                km: alone.then(|| Beside {
                    at: on_earth(own.middle),
                    sides: own.sides(room),
                }),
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
    /// Above 0 it bends to the left of who goes, below it to the right.
    bow: f64,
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
            bow,
        }
    }

    /// The sides of its middle: of an arc the outer one, of a straight line
    /// both, the one with more room first.
    fn sides(&self, room: impl Fn(Point) -> f64) -> Vec<[f64; 2]> {
        let [from, to] = self.ends;
        let left = [
            (from[1] - to[1]) / self.length,
            (to[0] - from[0]) / self.length,
        ];
        let beside = |side: f64| {
            let off = side * self.length / 4.0;
            room([
                self.middle[0] + left[0] * off,
                self.middle[1] + left[1] * off,
            ])
        };
        let sides = if self.bow != 0.0 {
            vec![self.bow.signum()]
        } else if beside(1.0) >= beside(-1.0) {
            vec![1.0, -1.0]
        } else {
            vec![-1.0, 1.0]
        };
        // On the screen y goes down.
        let out = |side: f64| [left[0] * side, -left[1] * side];
        sides.into_iter().map(out).collect()
    }

    fn distance(&self, point: Point) -> f64 {
        self.points
            .windows(2)
            .map(|part| {
                let along = along([part[0], part[1]], point).clamp(0.0, 1.0);
                let [x, y] = [0, 1].map(|i| part[0][i] + (part[1][i] - part[0][i]) * along);
                apart(point, [x, y])
            })
            .fold(f64::INFINITY, f64::min)
    }
}

fn apart(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far along a line a point lies: 0 at its start, 1 at its end.
fn along([from, to]: [Point; 2], point: Point) -> f64 {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    ((point[0] - from[0]) * dx + (point[1] - from[1]) * dy) / (dx * dx + dy * dy)
}

/// The straight line if there is room for it, else the arc with the most. A
/// way with one back bends to its right, and so do they both.
fn freest(straight: Drawn, back: bool, stops: &[Point], drawn: &[(usize, Drawn)]) -> Drawn {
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
        let middle = drawn.iter().map(|(_, other)| other.distance(line.middle));
        over.chain(middle).fold(f64::INFINITY, f64::min) / line.length
    };
    let mut best = if back {
        Drawn::new(ends, -BOWS[0])
    } else {
        straight
    };
    let mut most = room(&best);
    for bow in BOWS {
        if most >= CLEAR {
            break;
        }
        let sides = if back { vec![-bow] } else { vec![bow, -bow] };
        for line in sides.into_iter().map(|bow| Drawn::new(ends, bow)) {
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
