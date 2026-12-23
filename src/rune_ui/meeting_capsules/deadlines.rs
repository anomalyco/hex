//! Presentation-owned deadlines; Rune wakes the UI without parked threads.
use super::*;

pub(super) struct Pending {
    due: Instant,
    current: Arc<AtomicU64>,
    generation: u64,
    fire: fn(&mut Capsule),
}

impl Pending {
    pub(super) fn new(
        delay: Duration,
        current: Arc<AtomicU64>,
        generation: u64,
        fire: fn(&mut Capsule),
    ) -> Self {
        Self {
            due: Instant::now() + delay,
            current,
            generation,
            fire,
        }
    }

    fn ready(slot: &mut Option<Self>, now: Instant, tx: &mut Tx) -> Option<fn(&mut Capsule)> {
        let pending = slot.as_ref()?;
        if pending.current.load(Ordering::SeqCst) != pending.generation {
            *slot = None;
            return None;
        }
        if pending.due > now {
            tx.wake_after(pending.due - now);
            return None;
        }
        slot.take().map(|pending| pending.fire)
    }
}

#[derive(Default)]
pub(super) struct Deadlines {
    pub(super) offer: Option<Pending>,
    panel: Option<Pending>,
    label: Option<Instant>,
    #[cfg(target_os = "linux")]
    unavailable: Option<(Instant, Box<dyn FnOnce() + Send>)>,
}

impl Capsule {
    pub(super) fn poll_deadlines(&mut self, now: Instant, tx: &mut Tx) -> bool {
        let mut changed = false;
        for fire in [
            Pending::ready(&mut self.deadlines.offer, now, tx),
            Pending::ready(&mut self.deadlines.panel, now, tx),
        ]
        .into_iter()
        .flatten()
        {
            fire(self);
            // The frame hook stepped the stage before this fired: a panel
            // that closed here needs another frame to play its exit, and
            // nothing else may ask for one (Wayland draws only on request).
            tx.wake_after(Duration::ZERO);
            changed = true;
        }
        let interval = match self.state {
            State::Reminder { .. } => Some(REMINDER_TICK),
            State::CallEnded {
                stops: Some((at, _)),
                ..
            } if at > now => Some(Duration::from_secs(1)),
            _ => None,
        };
        if let Some(interval) = interval {
            let due = self.deadlines.label.get_or_insert(now + interval);
            if *due <= now {
                *due = now + interval;
                changed = true;
            }
            tx.wake_after(*due - now);
        } else {
            self.deadlines.label = None;
        }
        if let Some((_, at)) = self.live.copied {
            let due = at + COPIED_FEEDBACK;
            if due <= now {
                self.live.copied = None;
                changed = true;
            } else {
                tx.wake_after(due - now);
            }
        }
        #[cfg(target_os = "linux")]
        if let Some((due, _)) = self.deadlines.unavailable.as_ref() {
            if *due <= now {
                if let Some((_, fire)) = self.deadlines.unavailable.take() {
                    fire();
                }
            } else {
                tx.wake_after(*due - now);
            }
        }
        changed
    }
}

impl MeetingCapsules {
    pub(super) fn timeout(&self, panel: OverlayHandle<Capsule>, generation: u64, delay: Duration) {
        let current = self.generation.clone();
        panel.update(move |capsule, tx| {
            if current.load(Ordering::SeqCst) == generation {
                capsule.deadlines.panel = Some(Pending::new(
                    delay,
                    current,
                    generation,
                    Capsule::expire_panel,
                ));
                tx.wake_after(delay);
            }
        });
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn when_offer_unshown(&self, unshown: impl FnOnce(String) + Send + 'static) {
        let (panel, current) = (self.panel_handle().clone(), self.generation.clone());
        let generation = current.load(Ordering::SeqCst);
        let handle = panel.clone();
        panel.update(move |capsule, tx| {
            if current.load(Ordering::SeqCst) != generation {
                return;
            }
            capsule.deadlines.unavailable = Some((
                Instant::now() + OFFER_CHECK,
                Box::new(move || {
                    if current.load(Ordering::SeqCst) == generation
                        && handle.availability() == rune::Availability::Unavailable
                    {
                        unshown(
                            handle
                                .failure()
                                .unwrap_or_else(|| "no reason given".to_owned()),
                        );
                    }
                }),
            ));
            tx.wake_after(OFFER_CHECK);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadlines_fire_once_and_a_replacement_cancels_old_work() {
        let current = Arc::new(AtomicU64::new(1));
        let now = Instant::now();
        let make = || {
            Some(Pending {
                due: now + Duration::from_secs(20),
                current: current.clone(),
                generation: 1,
                fire: Capsule::close,
            })
        };
        let mut pending = make();
        let mut tx = Tx::default();
        assert!(Pending::ready(&mut pending, now, &mut tx).is_none());
        assert!(pending.is_some());
        assert!(Pending::ready(&mut pending, now + Duration::from_secs(20), &mut tx).is_some());
        assert!(Pending::ready(&mut pending, now + Duration::from_secs(21), &mut tx).is_none());
        pending = make();
        current.store(2, Ordering::SeqCst);
        assert!(Pending::ready(&mut pending, now + Duration::from_secs(21), &mut tx).is_none());
        assert!(pending.is_none());
    }

    #[test]
    fn a_timed_out_notice_asks_for_the_frame_that_plays_its_exit() {
        let kind = Kind::AutoStarted {
            title: "Call".into(),
            app: "Slack".into(),
            application: None,
        };
        let size = (MEETING_PANEL_WIDTH, MEETING_PANEL_HEIGHT);
        let (mut rt, _, _) = super::super::tests::runtime(kind, false, true, size);
        rt.poll = Some(poll);
        rt.update(|c, tx| {
            let now = tx.clock();
            c.settle_stage(now);
        });
        rt.settle_all();
        rt.frame(0.);
        assert!(rt.state.is_shown());
        rt.update(|c, _| {
            let current = Arc::new(AtomicU64::new(1));
            c.deadlines.panel = Some(Pending::new(
                Duration::ZERO,
                current,
                1,
                Capsule::expire_panel,
            ));
        });
        rt.frame(1.);
        assert!(!rt.state.is_shown());
        assert!(
            rt.wake_deadline().is_some_and(|due| due <= 1. + 1. / 30.),
            "the exit must not wait for an unrelated wake: {:?}",
            rt.wake_deadline()
        );
    }
}
