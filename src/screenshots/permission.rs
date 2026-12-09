//! The non-blocking permission read stays on the tap; only a missing grant
//! needs the fresh permission worker. Completion still validates its session.

pub(super) fn open(
    verified: bool,
    usable: impl FnOnce() -> bool,
    complete: impl FnOnce(bool, bool) + Send + 'static,
    request: impl FnOnce(Box<dyn FnOnce(bool) + Send>) -> bool,
) -> bool {
    if verified || usable() {
        complete(true, true);
        true
    } else {
        request(Box::new(move |allowed| complete(allowed, false)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::RecordKind;
    use crate::screenshots::picker::{Front, PermissionOutcome, Purpose};
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_verified_or_usable_grant_never_requests_a_worker() {
        for verified in [false, true] {
            let calls = Arc::new(Mutex::new(Vec::new()));
            let completed = calls.clone();
            assert!(open(
                verified,
                || {
                    assert!(!verified);
                    true
                },
                move |allowed, fast| completed.lock().unwrap().push((allowed, fast)),
                |_| panic!("already allowed: no thread or fresh permission check"),
            ));
            assert_eq!(*calls.lock().unwrap(), [(true, true)]);
        }
    }

    #[test]
    fn only_the_slow_path_waits_and_its_cancelled_reply_cannot_open_a_new_session() {
        for allowed in [false, true] {
            let front = Arc::new(Mutex::new(Front::new()));
            let id = front
                .lock()
                .unwrap()
                .begin_picker(Purpose::Shot, RecordKind::Area)
                .unwrap();
            let state = front.clone();
            let mut pending = None;
            assert!(open(
                false,
                || false,
                move |grant, fast| {
                    assert!(!fast);
                    assert_eq!(grant, allowed);
                    assert_eq!(
                        state
                            .lock()
                            .unwrap()
                            .picker_permission(id, grant, true, true),
                        PermissionOutcome::Stale
                    );
                },
                |reply| {
                    pending = Some(reply);
                    true
                }
            ));
            let mut state = front.lock().unwrap();
            assert_eq!(state.cancel_picker(), Some(id));
            let next = state.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
            drop(state);
            pending.unwrap()(allowed);
            assert!(matches!(
                front
                    .lock()
                    .unwrap()
                    .picker_permission(next, true, true, true),
                PermissionOutcome::Allowed(_)
            ));
        }
    }

    #[test]
    fn a_cancel_after_fast_completion_was_queued_still_rejects_the_stage() {
        let mut front = Front::new();
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        assert!(open(
            false,
            || true,
            move |allowed, fast| send.send((allowed, fast)).unwrap(),
            |_| unreachable!()
        ));
        assert_eq!(front.cancel_picker(), Some(id));
        let (allowed, fast) = receive.recv().unwrap();
        assert!(fast);
        assert_eq!(
            front.picker_permission(id, allowed, true, true),
            PermissionOutcome::Stale
        );
    }

    #[test]
    fn a_missing_grant_completes_only_when_the_permission_worker_replies() {
        for allowed in [false, true] {
            let (send, receive) = std::sync::mpsc::channel();
            let mut pending = None;
            assert!(open(
                false,
                || false,
                move |allowed, fast| send.send((allowed, fast)).unwrap(),
                |reply| {
                    pending = Some(reply);
                    true
                }
            ));
            assert!(receive.try_recv().is_err());
            pending.unwrap()(allowed);
            assert_eq!(receive.recv().unwrap(), (allowed, false));
        }
    }

    #[test]
    fn a_worker_spawn_failure_is_returned_to_the_controller() {
        assert!(!open(
            false,
            || false,
            |_, _| panic!("no completion"),
            |_| false
        ));
    }
}
