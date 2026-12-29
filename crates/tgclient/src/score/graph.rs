//! The score screen's graph worked out, for either interface to draw: the
//! scales, their marks and each side's line
//! ([scoring#score-graph](../../../../docs/spec/scoring.toml)).

use bevy::prelude::*;
use tgdata::widgets::Rect;

/// The most marks along the bottom and up the side, where the layout
/// doesn't say.
pub(super) const MOST: [usize; 2] = [20, 5];
/// How thick an axis or a mark is, and a side's line.
const AXIS: f32 = 1.0;
const LINE: f32 = 2.0;

/// One statistic of each side as recorded, and the scales it's drawn to.
pub(super) struct Chart {
    lines: Vec<Vec<f32>>,
    /// How many times it was recorded.
    records: usize,
    /// The minutes marked along the bottom.
    minutes: Vec<usize>,
    /// The values marked up the side, lowest first.
    marks: Vec<i64>,
}

/// A node for an axis or a mark that still shows once scaled down.
pub(super) fn thin() -> Node {
    Node {
        min_width: px(AXIS),
        min_height: px(AXIS),
        ..default()
    }
}

/// A straight stroke: a bar over `at`, turned about its middle.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Stroke {
    pub at: Rect,
    turn: f32,
}

impl Stroke {
    /// From `a` to `b`.
    fn between(a: Vec2, b: Vec2) -> Stroke {
        let (middle, along) = ((a + b) / 2.0, b - a);
        let half = Vec2::new(along.length(), LINE) / 2.0;
        Stroke {
            at: Rect {
                left: middle.x - half.x,
                top: middle.y - half.y,
                right: middle.x + half.x,
                bottom: middle.y + half.y,
            },
            turn: along.y.atan2(along.x),
        }
    }

    /// What turns the node drawing a side's line. Rounded to whole pixels
    /// as others are, equally thick lines would come out uneven.
    pub fn turned(&self) -> impl Bundle {
        let turn = UiTransform::from_rotation(Rot2::radians(self.turn));
        (
            turn,
            LayoutConfig {
                use_rounding: false,
            },
        )
    }
}

/// 1, 2, 5, 10, 20, 50 and so on.
fn steps() -> impl Iterator<Item = i64> {
    (0..18).flat_map(|p| [1, 2, 5].map(|s| s * 10_i64.pow(p)))
}

impl Chart {
    /// Of each side's recorded values, oldest first, or none for a statistic
    /// with no numbers, recorded `records` times, with no more marks along
    /// the bottom and up the side than given.
    pub fn of(lines: Vec<Vec<f32>>, records: usize, [most_across, most_up]: [usize; 2]) -> Chart {
        let counted = |step: &i64| records / *step as usize;
        let step = steps().find(|s| counted(s) <= most_across).unwrap_or(1);
        let minutes = (0..counted(&step).max(2))
            .map(|i| i * step as usize)
            .collect();
        let values = || lines.iter().flatten().copied().filter(|v| v.is_finite());
        let (low, high) = (values().fold(0.0, f32::min), values().fold(0.0, f32::max));
        let ends = |step: i64| {
            let of = |v: f32| f64::from(v) / step as f64;
            (of(low).floor() as i64, of(high).ceil() as i64)
        };
        let fits = |s: &i64| (ends(*s).1 - ends(*s).0) < most_up as i64;
        let step = steps().find(fits).unwrap_or(1);
        let (first, last) = ends(step);
        // Nothing but 0 still has a scale.
        let last = last.max(first + 1);
        Chart {
            lines,
            records,
            minutes,
            marks: (first..=last).map(|i| i * step).collect(),
        }
    }

    /// How far along `at` the record made at `minute` is.
    fn x(&self, minute: usize, at: Rect) -> f32 {
        let spans = self.records.saturating_sub(1).max(1);
        at.left + at.width() * minute as f32 / spans as f32
    }

    /// How far down `at` the value `v` is.
    fn y(&self, v: f64, at: Rect) -> f32 {
        let (low, high) = (
            self.marks[0] as f64,
            self.marks[self.marks.len() - 1] as f64,
        );
        at.bottom - at.height() * ((v - low) / (high - low)) as f32
    }

    /// The marks along the bottom of `at`: how far along each is, and the
    /// minute it says.
    pub fn across(&self, at: Rect) -> Vec<(f32, String)> {
        let mark = |&m: &usize| (self.x(m, at), m.to_string());
        self.minutes.iter().map(mark).collect()
    }

    /// The marks up the side of `at`: how far down each is, and its value.
    pub fn up(&self, at: Rect) -> Vec<(f32, String)> {
        let mark = |&v: &i64| (self.y(v as f64, at), v.to_string());
        self.marks.iter().map(mark).collect()
    }

    /// The axes along the left and bottom of `at`, with their marks
    /// standing `long` out of it below and to the left.
    pub fn axes(&self, at: Rect, long: [f32; 2]) -> Vec<Rect> {
        let [below, beside] = long;
        let corner = Vec2::new(at.left, at.bottom);
        let mut from = vec![
            (Vec2::new(at.left, at.top), corner),
            (corner, Vec2::new(at.right, at.bottom)),
        ];
        from.extend(self.across(at).iter().map(|&(x, _)| {
            let foot = Vec2::new(x, at.bottom);
            (foot, foot + Vec2::Y * below)
        }));
        from.extend(self.up(at).iter().map(|&(y, _)| {
            let foot = Vec2::new(at.left, y);
            (foot - Vec2::X * beside, foot)
        }));
        (from.into_iter())
            .map(|(a, b)| Rect {
                left: a.x,
                top: a.y,
                right: b.x.max(a.x + AXIS),
                bottom: b.y.max(a.y + AXIS),
            })
            .collect()
    }

    /// The line of the side at `side` over `at`, from record to record.
    pub fn line(&self, side: usize, at: Rect) -> Vec<Stroke> {
        let Some(values) = self.lines.get(side) else {
            return Vec::new();
        };
        let point = |(i, &v): (usize, &f32)| Vec2::new(self.x(i, at), self.y(f64::from(v), at));
        let mut points: Vec<Vec2> = values.iter().enumerate().map(point).collect();
        // Level stretches are one stroke.
        let mut i = 1;
        while i + 1 < points.len() {
            match points[i - 1].y == points[i].y && points[i].y == points[i + 1].y {
                true => _ = points.remove(i),
                false => i += 1,
            }
        }
        (points.windows(2))
            .map(|p| Stroke::between(p[0], p[1]))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Rect = Rect {
        left: 0.0,
        top: 0.0,
        right: 200.0,
        bottom: 100.0,
    };

    fn recorded(times: usize, last: f32) -> Vec<f32> {
        let mut values = vec![0.0; times];
        *values.last_mut().unwrap() = last;
        values
    }

    #[test]
    fn minutes_are_marked_at_the_smallest_step_that_keeps_to_the_most() {
        // `scoring#score-graph`
        let marked = |records| Chart::of(vec![recorded(records, 1.0)], records, MOST).minutes;
        assert_eq!(marked(21), (0..10).map(|i| i * 2).collect::<Vec<_>>());
        assert_eq!(marked(20), (0..20).collect::<Vec<_>>());
        assert_eq!(marked(1), [0, 1]);
        // A favourite has no values, but was recorded as often.
        let favourite = Chart::of(vec![Vec::new()], 21, MOST);
        assert_eq!(favourite.minutes, marked(21));
        assert!(favourite.line(0, AT).is_empty());
    }

    #[test]
    fn values_are_marked_from_the_lowest_to_the_highest_with_0_among_them() {
        // `scoring#score-graph`
        let marked = |lines: &[&[f32]]| {
            let lines = lines.iter().map(|l| l.to_vec()).collect();
            Chart::of(lines, 2, MOST).marks
        };
        assert_eq!(marked(&[&[0.0, 130.0], &[20.0, 5.0]]), [0, 50, 100, 150]);
        assert_eq!(marked(&[&[0.0, 0.0]]), [0, 1]);
        assert_eq!(marked(&[&[-3.0, 4.0]]), [-4, -2, 0, 2, 4]);
        assert_eq!(marked(&[&[-3.0, -1.0]]), [-3, -2, -1, 0]);
        assert_eq!(marked(&[]), [0, 1]);
    }

    #[test]
    fn a_line_joins_records_spaced_evenly_with_level_stretches_as_one() {
        let chart = Chart::of(vec![vec![0.0, 0.0, 0.0, 0.0, 1.0], vec![1.0]], 5, MOST);
        let line = chart.line(0, AT);
        assert_eq!(line.len(), 2);
        assert_eq!((line[0].at.left, line[0].at.right), (0.0, 150.0));
        assert_eq!(line[0].turn, 0.0);
        // Up to the right.
        assert!(line[1].turn < 0.0);
        // One record makes no line.
        assert!(chart.line(1, AT).is_empty());
    }
}
