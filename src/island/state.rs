#![allow(dead_code)]
//! State machine Dynamic Island dengan prioritas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IslandState {
    Idle,
    Compact,
    Expanded,
    Osd,
    Notification,
}
impl IslandState {
    pub fn priority(self) -> u8 {
        match self {
            Self::Notification => 1,
            Self::Osd => 2,
            Self::Expanded => 3,
            Self::Compact => 4,
            Self::Idle => 5,
        }
    }
    pub fn size(self) -> (i32, i32) {
        use super::config::*;
        match self {
            Self::Idle => (IDLE_W, IDLE_H),
            Self::Compact => (COMPACT_W, COMPACT_H),
            Self::Osd => (OSD_W, OSD_H),
            Self::Notification => (NOTIFICATION_W, NOTIFICATION_H),
            Self::Expanded => (EXPANDED_W, EXPANDED_H),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn priority_order() {
        assert!(IslandState::Notification.priority() < IslandState::Osd.priority());
        assert!(IslandState::Expanded.priority() < IslandState::Idle.priority());
    }
}
