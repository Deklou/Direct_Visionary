//! Only the socket worker produces these events. The game must never wait for
//! it, including when a producer is preempted halfway through a publication.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug)]
pub struct Notice {
    pub name: &'static str,
    pub client: u64,
    pub generation: u64,
    pub time: u64,
}

// One bounded capture per launch. No recycling, pointer sharing or reader lock.
pub struct Inbox {
    slots: Box<[OnceLock<Notice>]>,
    reserved: AtomicUsize,
}

const CLOSED: usize = usize::MAX;

impl Inbox {
    pub fn new(limit: usize) -> Self {
        Self {
            slots: (0..limit).map(|_| OnceLock::new()).collect(),
            reserved: AtomicUsize::new(0),
        }
    }

    pub fn push(&self, notice: Notice) {
        let mut i = self.reserved.load(Ordering::Acquire);
        while i != CLOSED {
            match self.reserved.compare_exchange_weak(i, i + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => {
                    if let Some(slot) = self.slots.get(i) {
                        let _ = slot.set(notice);
                    }
                    break;
                }
                Err(next) => i = next,
            }
        }
    }

    // Snapshot once. A reservation still being written goes into the next
    // batch, or counts as lost if this is the final callback.
    pub fn drain(&self, cursor: &mut usize, close: bool, mut emit: impl FnMut(Notice)) -> usize {
        let end = if close {
            self.reserved.swap(CLOSED, Ordering::AcqRel)
        } else {
            self.reserved.load(Ordering::Acquire)
        };
        if end == CLOSED { return 0; }
        while *cursor < end {
            let Some(slot) = self.slots.get(*cursor) else {
                let overflow = end - *cursor;
                *cursor = end;
                return overflow;
            };
            let Some(&notice) = slot.get() else { break };
            emit(notice);
            *cursor += 1;
        }
        if close { end - *cursor } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(generation: u64) -> Notice {
        Notice { name: "received", client: 1, generation, time: generation }
    }

    #[test]
    fn preempted_worker_does_not_block_samples_or_reorder_events() {
        let inbox = Inbox::new(2);
        let mut cursor = 0;
        inbox.reserved.store(1, Ordering::Release);
        assert_eq!(inbox.drain(&mut cursor, false, |_| panic!()), 0);
        inbox.slots[0].set(notice(1)).unwrap();
        inbox.push(notice(2));
        let mut seen = Vec::new();
        assert_eq!(inbox.drain(&mut cursor, false, |n| seen.push(n.generation)), 0);
        assert_eq!(seen, [1, 2]);
        assert_eq!(inbox.drain(&mut cursor, true, |_| panic!()), 0);
    }

    #[test]
    fn unfinished_or_excess_notices_invalidate_the_capture() {
        let inbox = Inbox::new(2);
        inbox.push(notice(1));
        inbox.reserved.store(2, Ordering::Release);
        let mut cursor = 0;
        assert_eq!(inbox.drain(&mut cursor, true, |n| assert_eq!(n.generation, 1)), 1);
        inbox.push(notice(3));
        assert_eq!(inbox.drain(&mut cursor, false, |_| panic!()), 0);

        let inbox = Inbox::new(1);
        let mut cursor = 0;
        for i in 0..4 { inbox.push(notice(i)); }
        assert_eq!(inbox.drain(&mut cursor, false, |n| assert_eq!(n.generation, 0)), 3);
        assert_eq!(inbox.drain(&mut cursor, true, |_| panic!()), 0);
    }

    #[test]
    fn concurrent_publications_arrive_exactly_once_before_install() {
        let inbox = Inbox::new(8192);
        let sent = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for i in 1..=4096 {
                    inbox.push(notice(i));
                    inbox.push(Notice { name: "prepared", ..notice(i) });
                    sent.store(i as usize, Ordering::Release);
                }
            });
            let mut cursor = 0;
            let mut count = 0;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while count < 8192 {
                assert!(std::time::Instant::now() < deadline);
                let installed = sent.load(Ordering::Acquire);
                let lost = inbox.drain(&mut cursor, false, |n| {
                    assert_eq!(n.client, 1);
                    assert_eq!(n.generation, count / 2 + 1);
                    assert_eq!(n.name, if count % 2 == 0 { "received" } else { "prepared" });
                    count += 1;
                });
                assert_eq!(lost, 0);
                assert!(cursor >= installed * 2);
                std::thread::yield_now();
            }
            assert_eq!(inbox.drain(&mut cursor, true, |_| panic!()), 0);
        });
    }
}
