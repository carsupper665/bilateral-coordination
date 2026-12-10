use crate::sensor::SensorFrame;
use serde::{Deserialize, Serialize};

// 實機試踩後依實測調整
const PRESS_RATIO: f64 = 0.65;
const RELEASE_RATIO: f64 = 0.55;
const HOLD_MS: u32 = 100;
const MIN_TOTAL_KG: f64 = 5.0;
// 同一側兩筆可用資料最多隔多久仍算連續；超過就重新計時。
const MAX_GAP_MS: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

#[derive(Default)]
struct SideState {
    pressed: bool,
    since: Option<u32>,
    last_t_ms: u32,
}

impl SideState {
    fn update(&mut self, side: Side, ratio: f64, t_ms: u32) -> Option<(Side, bool, u32)> {
        if t_ms.wrapping_sub(self.last_t_ms) > MAX_GAP_MS {
            self.since = None;
        }
        self.last_t_ms = t_ms;
        let active = if self.pressed {
            ratio <= RELEASE_RATIO
        } else {
            ratio >= PRESS_RATIO
        };
        if !active {
            self.since = None;
            return None;
        }
        let elapsed = t_ms.wrapping_sub(*self.since.get_or_insert(t_ms));
        if elapsed >= (1 << 31) {
            self.since = Some(t_ms);
            return None;
        }
        if elapsed >= HOLD_MS {
            self.pressed = !self.pressed;
            self.since = None;
            return Some((side, self.pressed, t_ms));
        }
        None
    }

    fn release(&mut self, side: Side) -> Option<(Side, bool, u32)> {
        self.since = None;
        std::mem::replace(&mut self.pressed, false).then_some((side, false, self.last_t_ms))
    }
}

#[derive(Default)]
pub(crate) struct Trigger {
    left: SideState,
    right: SideState,
}

pub(crate) fn shares(kg: [f64; 4]) -> Option<(f64, f64)> {
    let [fl, fr, rl, rr] = kg;
    let (left, right) = (fl + rl, fr + rr);
    let total = left + right;
    (total >= MIN_TOTAL_KG).then(|| (left / total, right / total))
}

impl Trigger {
    /// 只收可用資料：四路都有效、都已校正、都是有限值（由核心過濾）。
    pub(crate) fn push(&mut self, frame: &SensorFrame, kg: [f64; 4]) -> Vec<(Side, bool, u32)> {
        let Some((left, right)) = shares(kg) else {
            self.left.last_t_ms = frame.t_ms[0];
            self.right.last_t_ms = frame.t_ms[1];
            return self.release_all();
        };
        let mut events: Vec<_> = [
            self.left.update(Side::Left, left, frame.t_ms[0]),
            self.right.update(Side::Right, right, frame.t_ms[1]),
        ]
        .into_iter()
        .flatten()
        .collect();
        events.sort_by_key(|e| e.1);
        events
    }

    pub(crate) fn release_all(&mut self) -> Vec<(Side, bool, u32)> {
        [
            self.left.release(Side::Left),
            self.right.release(Side::Right),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t_ms: u32, left_ratio: f64, total_kg: f64) -> (SensorFrame, [f64; 4]) {
        let (left, right) = (total_kg * left_ratio, total_kg * (1.0 - left_ratio));
        let frame = SensorFrame {
            version: 1,
            seq: 0,
            t_ms: [
                t_ms,
                t_ms.wrapping_add(1),
                t_ms.wrapping_add(2),
                t_ms.wrapping_add(3),
            ],
            raw: [0; 4],
            valid_mask: 0x0F,
        };
        (frame, [left * 0.4, right * 0.4, left * 0.6, right * 0.6])
    }

    /// 依序送出各步；同一次呼叫裡兩步之間每 20 ms 補一包上一步的值，模擬連續資料流。
    fn feed(t: &mut Trigger, steps: &[(u32, f64, f64)]) -> Vec<(Side, bool, u32)> {
        let mut out = Vec::new();
        let mut prev: Option<(u32, f64, f64)> = None;
        for &(ms, r, kg) in steps {
            if let Some((mut at, pr, pkg)) = prev {
                while ms.wrapping_sub(at) > 20 {
                    at = at.wrapping_add(20);
                    let (f, k) = sample(at, pr, pkg);
                    out.extend(t.push(&f, k));
                }
            }
            let (f, k) = sample(ms, r, kg);
            out.extend(t.push(&f, k));
            prev = Some((ms, r, kg));
        }
        out
    }

    fn feed_raw(t: &mut Trigger, steps: &[(u32, f64)]) -> Vec<(Side, bool, u32)> {
        steps
            .iter()
            .flat_map(|&(ms, r)| {
                let (f, k) = sample(ms, r, 60.0);
                t.push(&f, k)
            })
            .collect()
    }

    #[test]
    fn tolerates_gaps_up_to_max_gap_and_restarts_after() {
        let mut ok = Trigger::default();
        assert_eq!(
            feed_raw(&mut ok, &[(0, 0.7), (60, 0.7), (100, 0.7)]),
            vec![(Side::Left, true, 100)]
        );
        let mut gap = Trigger::default();
        assert!(feed_raw(&mut gap, &[(0, 0.7), (40, 0.7), (101, 0.7), (160, 0.7)]).is_empty());
        assert_eq!(
            feed_raw(&mut gap, &[(201, 0.7)]),
            vec![(Side::Left, true, 201)]
        );
        // 放開也一樣要連續
        assert!(feed_raw(&mut gap, &[(220, 0.5), (300, 0.5)]).is_empty());
        assert_eq!(
            feed_raw(&mut gap, &[(350, 0.5), (400, 0.5)]),
            vec![(Side::Left, false, 400)]
        );
    }

    #[test]
    fn single_sustained_and_brief_presses() {
        let mut t = Trigger::default();
        assert_eq!(
            feed(
                &mut t,
                &[
                    (0, 0.7, 60.0),
                    (99, 0.7, 60.0),
                    (100, 0.7, 60.0),
                    (200, 0.5, 60.0),
                    (299, 0.5, 60.0),
                    (300, 0.5, 60.0)
                ]
            ),
            vec![(Side::Left, true, 100), (Side::Left, false, 300)]
        );
        let mut long = Trigger::default();
        let steps: Vec<_> = (0..=3000).step_by(20).map(|ms| (ms, 0.8, 60.0)).collect();
        assert_eq!(feed(&mut long, &steps), vec![(Side::Left, true, 100)]);

        let mut spike = Trigger::default();
        assert_eq!(
            feed(
                &mut spike,
                &[
                    (0, 0.7, 60.0),
                    (90, 0.7, 60.0),
                    (100, 0.6, 60.0),
                    (200, 0.7, 60.0),
                    (300, 0.7, 60.0),
                    (400, 0.5, 60.0),
                    (450, 0.5, 60.0),
                    (480, 0.8, 60.0),
                    (600, 0.8, 60.0),
                ]
            ),
            vec![(Side::Left, true, 300)]
        );
    }

    #[test]
    fn alternating_low_weight_and_wraparound() {
        let mut t = Trigger::default();
        assert_eq!(
            feed(
                &mut t,
                &[
                    (0, 0.7, 60.0),
                    (100, 0.7, 60.0),
                    (200, 0.5, 60.0),
                    (300, 0.5, 60.0),
                    (400, 0.3, 60.0),
                    (500, 0.3, 60.0),
                    (600, 0.5, 60.0),
                    (700, 0.5, 60.0)
                ]
            ),
            vec![
                (Side::Left, true, 100),
                (Side::Left, false, 300),
                (Side::Right, true, 501),
                (Side::Right, false, 701)
            ]
        );
        assert_eq!(
            feed(
                &mut t,
                &[
                    (800, 0.8, 4.9),
                    (950, 0.8, 4.9),
                    (1000, 0.8, 60.0),
                    (1100, 0.8, 60.0),
                    (1120, 0.8, 4.9)
                ]
            ),
            vec![(Side::Left, true, 1100), (Side::Left, false, 1120)]
        );
        assert_eq!(
            feed_raw(
                &mut t,
                &[
                    (u32::MAX - 50, 0.7),
                    (u32::MAX - 10, 0.7),
                    (30, 0.7),
                    (50, 0.7)
                ]
            ),
            vec![(Side::Left, true, 50)]
        );
    }
}
