use crate::sensor::SensorFrame;
use serde::{Deserialize, Serialize};

// 實機試踩後依實測調整
const PRESS_RATIO: f64 = 0.65;
const RELEASE_RATIO: f64 = 0.55;
const PRESS_HOLD_MS: u32 = 300;
const RELEASE_HOLD_MS: u32 = 100;
const MIN_TOTAL_KG: f64 = 0.6;
// HX711 可能以約 10 SPS 更新，USB 封包在兩次取樣間會重複時間戳。
const MAX_GAP_MS: u32 = 150;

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
        let (active, hold_ms) = if self.pressed {
            (ratio <= RELEASE_RATIO, RELEASE_HOLD_MS)
        } else {
            (ratio >= PRESS_RATIO, PRESS_HOLD_MS)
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
        if elapsed >= hold_ms {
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
        let steps = [(0, 0.7), (150, 0.7), (300, 0.7)];
        assert_eq!(feed_raw(&mut ok, &steps), vec![(Side::Left, true, 300)]);

        let mut gap = Trigger::default();
        assert!(feed_raw(&mut gap, &steps[..2]).is_empty());
        assert!(feed_raw(&mut gap, &[(301, 0.7), (451, 0.7), (600, 0.7)]).is_empty());
        assert_eq!(feed_raw(&mut gap, &[(601, 0.7)]), vec![(Side::Left, true, 601)]);

        assert!(feed_raw(&mut gap, &[(700, 0.5), (851, 0.5), (940, 0.5)]).is_empty());
        assert_eq!(feed_raw(&mut gap, &[(951, 0.5)]), vec![(Side::Left, false, 951)]);
    }

    #[test]
    fn accepts_hx711_cadence_without_counting_duplicate_frames_as_time() {
        let mut trigger = Trigger::default();
        let repeated: Vec<_> = (0..=3).flat_map(|i| [(i * 89, 0.75); 7]).collect();
        assert!(feed_raw(&mut trigger, &repeated).is_empty());
        assert_eq!(feed_raw(&mut trigger, &[(356, 0.75)]), vec![(Side::Left, true, 356)]);
        assert!(feed_raw(&mut trigger, &[(445, 0.5), (445, 0.5), (534, 0.5)]).is_empty());
        assert_eq!(feed_raw(&mut trigger, &[(623, 0.5)]), vec![(Side::Left, false, 623)]);
    }

    #[test]
    fn requires_continuous_weight_and_ratio_and_releases_without_a_long_hold() {
        let mut trigger = Trigger::default();
        assert!(feed(&mut trigger, &[
            (0, 1.0, 0.59), (1_600, 1.0, 0.6), (1_899, 1.0, 0.6),
        ]).is_empty());
        assert!(feed(&mut trigger, &[(1_900, 0.5, 0.6)]).is_empty());
        assert!(feed(&mut trigger, &[(2_300, 1.0, 0.6), (2_599, 1.0, 0.6)]).is_empty());
        assert_eq!(feed(&mut trigger, &[(2_600, 1.0, 0.6), (2_620, 1.0, 0.59)]), vec![
            (Side::Left, true, 2_600), (Side::Left, false, 2_620),
        ]);

        let mut short_spike = Trigger::default();
        assert!(feed(&mut short_spike, &[
            (0, 0.8, 0.0), (100, 0.8, 20.0), (220, 0.8, 0.0),
        ]).is_empty());
    }

    #[test]
    fn starts_at_300ms_and_releases_at_100ms() {
        let mut trigger = Trigger::default();
        let samples = [(0, 0.8), (90, 0.8), (180, 0.8), (270, 0.8), (299, 0.8)];
        assert!(feed_raw(&mut trigger, &samples).is_empty());
        assert_eq!(feed_raw(&mut trigger, &[(300, 0.8)]), vec![(Side::Left, true, 300)]);
        assert!(feed_raw(&mut trigger, &[(400, 0.5), (499, 0.5)]).is_empty());
        assert_eq!(feed_raw(&mut trigger, &[(500, 0.5)]), vec![(Side::Left, false, 500)]);
    }

    #[test]
    fn alternates_sides_and_handles_clock_wraparound() {
        let mut trigger = Trigger::default();
        assert_eq!(feed(&mut trigger, &[
            (0, 0.7, 60.0), (600, 0.7, 60.0),
            (700, 0.5, 60.0), (800, 0.5, 60.0),
            (900, 0.3, 60.0), (1_500, 0.3, 60.0),
            (1_600, 0.5, 60.0), (1_700, 0.5, 60.0),
        ]), vec![
            (Side::Left, true, 300), (Side::Left, false, 800),
            (Side::Right, true, 1_201), (Side::Right, false, 1_701),
        ]);

        let mut wrap = Trigger::default();
        let start = u32::MAX - 400;
        let steps: Vec<_> = (0..=6).map(|i| (start.wrapping_add(i * 100), 0.7)).collect();
        assert_eq!(feed_raw(&mut wrap, &steps), vec![(Side::Left, true, start.wrapping_add(300))]);
    }
}
