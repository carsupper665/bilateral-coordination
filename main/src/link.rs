use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::Instant;

// 實機試踩後依實測調整
pub(crate) const STALE_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkState {
    NeverConnected,
    Connected,
    Stale,
    Disconnected,
}

pub(crate) struct Link {
    state: LinkState,
    last_activity: Option<Instant>,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            state: LinkState::NeverConnected,
            last_activity: None,
        }
    }
}

impl Link {
    pub(crate) fn state(&self) -> LinkState {
        self.state
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        (self.state == LinkState::Connected)
            .then_some(self.last_activity)?
            .map(|t| t + STALE_TIMEOUT)
    }

    pub(crate) fn on_link(&mut self, connected: bool, now: Instant) -> Option<LinkState> {
        self.last_activity = connected.then_some(now);
        self.transition(if connected {
            LinkState::Connected
        } else {
            LinkState::Disconnected
        })
    }

    pub(crate) fn on_frame(&mut self, now: Instant) -> Option<LinkState> {
        if matches!(self.state, LinkState::Connected | LinkState::Stale) {
            self.last_activity = Some(now);
            return self.transition(LinkState::Connected);
        }
        None
    }

    pub(crate) fn check_stale(&mut self, now: Instant) -> Option<LinkState> {
        let last = (self.state == LinkState::Connected).then_some(self.last_activity)??;
        if now.saturating_duration_since(last) >= STALE_TIMEOUT {
            self.last_activity = None;
            return self.transition(LinkState::Stale);
        }
        None
    }

    fn transition(&mut self, next: LinkState) -> Option<LinkState> {
        (self.state != next).then(|| {
            self.state = next;
            next
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_across_connect_stale_recover_and_disconnect() {
        let t0 = Instant::from_std(std::time::Instant::now());
        let mut link = Link::default();
        assert_eq!(link.state(), LinkState::NeverConnected);
        assert_eq!(link.deadline(), None);
        assert_eq!(link.on_frame(t0), None);
        assert_eq!(link.check_stale(t0 + Duration::from_secs(1)), None);

        assert_eq!(link.on_link(true, t0), Some(LinkState::Connected));
        assert_eq!(link.on_link(true, t0), None);

        let t1 = t0 + Duration::from_millis(200);
        assert_eq!(link.on_frame(t1), None);
        assert_eq!(link.check_stale(t1 + Duration::from_millis(499)), None);

        let t2 = t1 + Duration::from_millis(600);
        assert_eq!(link.check_stale(t2), Some(LinkState::Stale));
        assert_eq!(link.check_stale(t2 + Duration::from_secs(1)), None);
        assert_eq!(link.deadline(), None);

        let t3 = t2 + Duration::from_millis(50);
        assert_eq!(link.on_frame(t3), Some(LinkState::Connected));
        assert_eq!(link.on_frame(t3 + Duration::from_millis(10)), None);

        assert_eq!(link.on_link(false, t3), Some(LinkState::Disconnected));
        assert_eq!(link.on_link(false, t3), None);
        assert_eq!(link.on_frame(t3 + Duration::from_millis(20)), None);
    }
}
