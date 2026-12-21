//! Bounded worker → controller notices: levels coalesce by dropping stale
//! ticks, while input/failure statuses queue briefly until the controller
//! drains them. The audio loop never blocks on the controller.

use std::collections::VecDeque;
use std::sync::mpsc::{SyncSender, TrySendError};

use crate::rune_ui::capture_capsule::hud::contract::{HudLevelFrame, HudStatus};

use super::model::PENDING_NOTICES_LIMIT;

pub(super) struct NoticeSender {
    tx: SyncSender<HudStatus>,
    pending: VecDeque<HudStatus>,
    #[cfg(test)]
    levels_dropped: u64,
    #[cfg(test)]
    statuses_dropped: u64,
}

impl NoticeSender {
    pub(super) fn new(tx: SyncSender<HudStatus>) -> Self {
        Self {
            tx,
            pending: VecDeque::new(),
            #[cfg(test)]
            levels_dropped: 0,
            #[cfg(test)]
            statuses_dropped: 0,
        }
    }

    /// A real peak frame; dropped when the controller's queue is full.
    pub(super) fn push_level(&mut self, frame: HudLevelFrame) {
        self.flush_pending();
        if self.tx.try_send(HudStatus::Levels(frame)).is_err() {
            self.count_level_drop();
        }
    }

    /// A failure/input change; held in a bounded pending queue while the
    /// controller's queue is full so it is not lost to a burst of levels.
    pub(super) fn push_status(&mut self, status: HudStatus) {
        match self.tx.try_send(status) {
            Ok(()) => {}
            Err(TrySendError::Full(status)) => {
                if self.pending.len() >= PENDING_NOTICES_LIMIT {
                    self.pending.pop_front();
                    self.count_status_drop();
                }
                self.pending.push_back(status);
            }
            Err(TrySendError::Disconnected(_)) => {
                self.pending.clear();
            }
        }
    }

    #[cfg(test)]
    fn count_level_drop(&mut self) {
        self.levels_dropped = self.levels_dropped.saturating_add(1);
    }

    #[cfg(not(test))]
    fn count_level_drop(&mut self) {}

    #[cfg(test)]
    fn count_status_drop(&mut self) {
        self.statuses_dropped = self.statuses_dropped.saturating_add(1);
    }

    #[cfg(not(test))]
    fn count_status_drop(&mut self) {}

    pub(super) fn flush_pending(&mut self) {
        while let Some(status) = self.pending.front() {
            match self.tx.try_send(status.clone()) {
                Ok(()) => {
                    self.pending.pop_front();
                }
                Err(TrySendError::Full(_)) => break,
                Err(TrySendError::Disconnected(_)) => {
                    self.pending.clear();
                    break;
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn levels_dropped(&self) -> u64 {
        self.levels_dropped
    }

    #[cfg(test)]
    pub(super) fn statuses_dropped(&self) -> u64 {
        self.statuses_dropped
    }
}
