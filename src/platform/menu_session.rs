use crate::action::CommanderAction;
use std::time::{Duration, Instant};

#[derive(PartialEq, Eq)]
enum Phase {
    Loading,
    Tracking,
    Invoking,
    Detached,
    Closed,
}

// Shared only for short state transitions. Never hold the lock across a Shell call.
pub(super) struct Gate {
    phase: Phase,
    deadline: Instant,
    pending: Option<(u32, Instant)>,
}

impl Gate {
    pub fn new(now: Instant) -> Self {
        Self {
            phase: Phase::Loading,
            deadline: now + Duration::from_secs(8),
            pending: None,
        }
    }

    pub fn start(&mut self, now: Instant) -> bool {
        if self.phase != Phase::Loading || now >= self.deadline {
            return false;
        }
        self.phase = Phase::Tracking;
        self.deadline = now + Duration::from_secs(4);
        true
    }

    pub fn route(&mut self, action: &CommanderAction, now: Instant) {
        if matches!(action, CommanderAction::Cancel | CommanderAction::GoBack) {
            if matches!(self.phase, Phase::Invoking | Phase::Detached) {
                self.phase = Phase::Detached;
            } else {
                self.close();
            }
        } else if self.phase == Phase::Tracking && self.pending.is_none() {
            self.pending = match action {
                CommanderAction::MenuLeft => Some(0x25),
                CommanderAction::MoveSelectionUp => Some(0x26),
                CommanderAction::MenuRight => Some(0x27),
                CommanderAction::MoveSelectionDown => Some(0x28),
                CommanderAction::Confirm | CommanderAction::OpenSelected => Some(0x0d),
                _ => None,
            }
            .map(|key| (key, now));
        }
    }

    pub fn heartbeat(&mut self, now: Instant) -> Result<Option<u32>, ()> {
        if self.phase != Phase::Tracking || now >= self.deadline {
            return Err(());
        }
        self.deadline = now + Duration::from_secs(4);
        // Do not replay a confirmation against a different item after a slow submenu opens.
        Ok(self.pending.take().and_then(|(key, sent)| {
            (now.duration_since(sent) < Duration::from_millis(150)).then_some(key)
        }))
    }

    pub fn claim(&mut self, now: Instant, id: i32, count: i32, focused: bool) -> Option<usize> {
        if self.phase != Phase::Tracking
            || now >= self.deadline
            || !focused
            || !(1..=count.min(0x7fff)).contains(&id)
        {
            self.close();
            return None;
        }
        self.phase = Phase::Invoking;
        self.deadline = now + Duration::from_secs(8);
        Some((id - 1) as usize)
    }

    pub fn close(&mut self) {
        self.phase = Phase::Closed;
        self.pending = None;
    }

    pub fn status(&mut self, now: Instant, focused: bool) -> Option<&'static str> {
        use crate::diagnostics::{Event, Shell, record};
        if !matches!(self.phase, Phase::Closed | Phase::Detached) {
            if now >= self.deadline {
                record(Event::Shell {
                    step: Shell::Timeout,
                    code: 0,
                });
            } else if !focused && self.phase != Phase::Invoking {
                record(Event::Shell {
                    step: Shell::LostFocus,
                    code: 0,
                });
            }
        }
        let reason = match self.phase {
            Phase::Closed => "已关闭 Windows 菜单",
            Phase::Detached => "已返回列表，已提交的 Windows 命令可能仍在处理",
            Phase::Invoking if now >= self.deadline => "Windows 命令仍在后台处理，请勿重复执行",
            Phase::Invoking => return None,
            _ if !focused => "窗口失焦，已关闭 Windows 菜单",
            _ if now >= self.deadline => "Windows 菜单响应超时，已返回列表",
            _ => return None,
        };
        self.close();
        Some(reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CommanderAction::*;

    #[test]
    fn cancel_during_load_never_opens_or_invokes() {
        let now = Instant::now();
        let mut gate = Gate::new(now);
        gate.route(&Cancel, now);
        assert!(gate.status(now, true).is_some());
        assert!(!gate.start(now));
        assert_eq!(gate.claim(now, 1, 3, true), None);
    }

    #[test]
    fn expired_or_unfocused_sessions_cannot_resume() {
        let now = Instant::now();
        let late = now + Duration::from_secs(9);
        let mut loading = Gate::new(now);
        assert!(!loading.start(late));
        assert!(loading.status(late, true).is_some());
        for (time, focused) in [(late, true), (now, false)] {
            let mut gate = Gate::new(now);
            assert!(gate.start(now));
            gate.route(&Confirm, now);
            assert!(gate.status(time, focused).is_some());
            assert!(gate.heartbeat(time).is_err());
            assert_eq!(gate.claim(time, 1, 1, true), None);
        }
    }

    #[test]
    fn only_live_menu_consumes_navigation_and_fresh_confirmation() {
        let now = Instant::now();
        let mut gate = Gate::new(now);
        gate.route(&OpenSelected, now);
        assert!(gate.start(now));
        assert_eq!(gate.heartbeat(now), Ok(None));
        for (action, key) in [
            (MenuLeft, 0x25),
            (MenuRight, 0x27),
            (MoveSelectionUp, 0x26),
            (MoveSelectionDown, 0x28),
            (OpenSelected, 13),
        ] {
            gate.route(&action, now);
            gate.route(&Confirm, now);
            assert_eq!(gate.heartbeat(now), Ok(Some(key)));
            assert_eq!(gate.heartbeat(now), Ok(None));
        }
        gate.route(&Confirm, now);
        let later = now + Duration::from_secs(1);
        assert_eq!(gate.heartbeat(later), Ok(None));
        gate.route(&OpenSelected, later);
        gate.route(&Cancel, later);
        assert!(gate.heartbeat(later).is_err());
        assert_eq!(gate.claim(later, 1, 1, true), None);
    }

    #[test]
    fn validate_returned_command_once_even_if_extension_stalls() {
        let now = Instant::now();
        for (id, focused) in [(-1, true), (0, true), (4, true), (1, false)] {
            let mut gate = Gate::new(now);
            assert!(gate.start(now));
            assert_eq!(gate.claim(now, id, 3, focused), None);
        }
        let mut gate = Gate::new(now);
        assert!(gate.start(now));
        for second in 1..12 {
            assert!(gate.heartbeat(now + Duration::from_secs(second)).is_ok());
        }
        let selected = now + Duration::from_secs(12);
        assert_eq!(gate.claim(selected, 3, 3, true), Some(2));
        assert!(
            gate.status(selected + Duration::from_secs(9), true)
                .is_some()
        );
        assert_eq!(gate.claim(selected, 3, 3, true), None);
        let mut gate = Gate::new(now);
        assert!(gate.start(now));
        assert_eq!(gate.claim(now, 1, 3, true), Some(0));
        assert_eq!(gate.claim(now, 1, 3, true), None);
    }
}
