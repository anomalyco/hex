//! Lock-free, allocation-free SPSC audio sample ring buffer for CoreAudio
//! real-time IOProc callbacks.
//!
//! CoreAudio invokes the process-tap IOProc on a real-time audio thread where
//! heap allocations, mutex locks, syscalls, and logging can cause audio
//! glitches or priority inversion. This ring buffer pre-allocates a fixed
//! power-of-two sample buffer once when the tap starts and hands mono `f32`
//! samples to the supervisor thread using acquire/release atomics only.

use std::cell::UnsafeCell;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use objc2_core_audio_types::{AudioBuffer, AudioBufferList};

/// Minimum sample buffer capacity (~2 s at 48 kHz = 96,000 -> 131,072 samples).
const MIN_RING_CAPACITY: usize = 16_384;

/// Shared storage and cursors for one SPSC mono sample ring.
struct SampleRing {
    storage: Box<[UnsafeCell<f32>]>,
    mask: usize,
    write: AtomicUsize,
    read: AtomicUsize,
    /// Wait-free re-entrancy guard on the producer side so `&SampleProducer`
    /// inside an `RcBlock` (`Fn`) cannot race even if a driver misbehaves.
    producing: AtomicBool,
    dropped: AtomicU64,
}

// SAFETY: Single-producer/single-consumer access is enforced by owning one
// `SampleProducer` and one `SampleConsumer` (neither is `Clone`), synchronized
// via Acquire/Release on `write` and `read`, and the wait-free `producing`
// guard prevents re-entrant producer access.
unsafe impl Sync for SampleRing {}

/// Real-time producer handle moved into a CoreAudio IOProc block.
pub(super) struct SampleProducer {
    ring: Arc<SampleRing>,
}

/// Supervisor-thread consumer handle owned by `ProcessTapSource`.
pub(super) struct SampleConsumer {
    ring: Arc<SampleRing>,
}

/// Allocates a new SPSC ring holding at least ~2 seconds of mono audio at
/// `sample_rate` (rounded up to a power of two).
pub(super) fn sample_ring(sample_rate: u32) -> (SampleProducer, SampleConsumer) {
    let target = (sample_rate as usize)
        .saturating_mul(2)
        .max(MIN_RING_CAPACITY);
    sample_ring_with_capacity(target)
}

/// Allocates a new SPSC ring with at least `min_capacity` samples (rounded up
/// to a power of two, minimum 2).
pub(super) fn sample_ring_with_capacity(min_capacity: usize) -> (SampleProducer, SampleConsumer) {
    let capacity = min_capacity.max(2).next_power_of_two();
    let storage = (0..capacity)
        .map(|_| UnsafeCell::new(0.0_f32))
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let ring = Arc::new(SampleRing {
        storage,
        mask: capacity - 1,
        write: AtomicUsize::new(0),
        read: AtomicUsize::new(0),
        producing: AtomicBool::new(false),
        dropped: AtomicU64::new(0),
    });
    (
        SampleProducer {
            ring: Arc::clone(&ring),
        },
        SampleConsumer { ring },
    )
}

struct ProducerGuard<'a>(&'a AtomicBool);

impl Drop for ProducerGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl SampleProducer {
    /// Reserves up to `count` writable slots and invokes `fill` to populate
    /// each slot directly without heap allocation. Samples beyond available
    /// capacity are counted as dropped.
    #[inline]
    fn write_frames(&self, count: usize, mut fill: impl FnMut(usize) -> f32) {
        if count == 0 {
            return;
        }
        if self.ring.producing.swap(true, Ordering::Acquire) {
            self.ring.dropped.fetch_add(count as u64, Ordering::Relaxed);
            return;
        }
        let _guard = ProducerGuard(&self.ring.producing);
        let capacity = self.ring.storage.len();
        let mask = self.ring.mask;
        let write = self.ring.write.load(Ordering::Relaxed);
        let read = self.ring.read.load(Ordering::Acquire);
        let used = write.wrapping_sub(read);
        let available = capacity.saturating_sub(used);
        let to_write = count.min(available);
        for index in 0..to_write {
            let slot = write.wrapping_add(index) & mask;
            // SAFETY: `slot` lies in `[write, read + capacity)`, disjoint
            // from slots the consumer may read (`[read, write)`), and
            // `ProducerGuard` guarantees exclusive producer access.
            unsafe {
                self.ring.storage[slot].get().write(fill(index));
            }
        }
        if to_write > 0 {
            self.ring
                .write
                .store(write.wrapping_add(to_write), Ordering::Release);
        }
        if to_write < count {
            self.ring
                .dropped
                .fetch_add((count - to_write) as u64, Ordering::Relaxed);
        }
    }

    /// Copies mono samples directly into the ring buffer without allocating.
    pub(super) fn push_slice(&self, samples: &[f32]) {
        self.write_frames(samples.len(), |index| samples[index]);
    }

    /// Downmixes interleaved multi-channel samples to mono directly into the
    /// ring buffer without allocating.
    pub(super) fn push_interleaved_mono(&self, samples: &[f32], channels: usize) {
        let channels = channels.max(1);
        let frames = samples.len() / channels;
        let inv = 1.0 / channels as f32;
        self.write_frames(frames, |frame| {
            let base = frame * channels;
            let mut sum = 0.0_f32;
            for ch in 0..channels {
                sum += samples[base + ch];
            }
            sum * inv
        });
    }

    /// Downmixes one CoreAudio `AudioBufferList` of 32-bit float samples into
    /// mono directly inside the ring buffer. Returns `false` only when the
    /// buffer layout is unsupported.
    ///
    /// # Safety
    /// `list` must point at a valid `AudioBufferList` of 32-bit float samples
    /// for the duration of this IOProc cycle.
    pub(super) unsafe fn push_audio_buffer_list(
        &self,
        list: NonNull<AudioBufferList>,
        channels: usize,
        non_interleaved: bool,
    ) -> bool {
        let list = unsafe { list.as_ref() };
        let count = list.mNumberBuffers as usize;
        let buffers: &[AudioBuffer] =
            unsafe { std::slice::from_raw_parts(list.mBuffers.as_ptr(), count) };
        match buffers {
            [] => true,
            [buffer] => {
                if buffer.mData.is_null() {
                    return true;
                }
                let interleaved = (buffer.mNumberChannels as usize).max(1);
                let len = buffer.mDataByteSize as usize / size_of::<f32>();
                let samples =
                    unsafe { std::slice::from_raw_parts(buffer.mData.cast::<f32>(), len) };
                if interleaved == 1 {
                    self.push_slice(samples);
                } else {
                    self.push_interleaved_mono(samples, interleaved);
                }
                true
            }
            many if non_interleaved || many.len() == channels => {
                let mut frames = usize::MAX;
                for buffer in many {
                    let len = if buffer.mData.is_null() {
                        0
                    } else {
                        buffer.mDataByteSize as usize / size_of::<f32>()
                    };
                    frames = frames.min(len);
                }
                if frames == usize::MAX || frames == 0 {
                    return true;
                }
                let inv = 1.0 / many.len() as f32;
                self.write_frames(frames, |frame| {
                    let mut sum = 0.0_f32;
                    for buffer in many {
                        // SAFETY: `frames <= mDataByteSize / 4` and `mData`
                        // is non-null because any null buffer made `frames == 0`.
                        sum += unsafe { *buffer.mData.cast::<f32>().add(frame) };
                    }
                    sum * inv
                });
                true
            }
            _ => false,
        }
    }
}

impl SampleConsumer {
    /// Returns whether no unread samples are currently queued.
    pub(super) fn is_empty(&self) -> bool {
        self.ring.write.load(Ordering::Acquire) == self.ring.read.load(Ordering::Relaxed)
    }

    /// Drains all currently queued samples into `out`, returning the number of
    /// samples appended.
    pub(super) fn drain_into(&mut self, out: &mut Vec<f32>) -> usize {
        let capacity = self.ring.storage.len();
        let mask = self.ring.mask;
        let read = self.ring.read.load(Ordering::Relaxed);
        let write = self.ring.write.load(Ordering::Acquire);
        let available = write.wrapping_sub(read).min(capacity);
        if available == 0 {
            return 0;
        }
        out.reserve(available);
        for index in 0..available {
            let slot = read.wrapping_add(index) & mask;
            // SAFETY: `slot` lies in `[read, write)`, written by the producer
            // before the Acquire/Release pair on `write`.
            let sample = unsafe { self.ring.storage[slot].get().read() };
            out.push(sample);
        }
        self.ring
            .read
            .store(read.wrapping_add(available), Ordering::Release);
        available
    }

    /// Discards all currently queued samples without copying them.
    pub(super) fn clear(&mut self) {
        let write = self.ring.write.load(Ordering::Acquire);
        self.ring.read.store(write, Ordering::Release);
    }

    /// Total samples dropped due to ring overflow since creation.
    #[cfg(test)]
    pub(super) fn dropped(&self) -> u64 {
        self.ring.dropped.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn ring_preserves_order_across_wrap_around_and_clear() {
        let (producer, mut consumer) = sample_ring_with_capacity(8);
        assert!(consumer.is_empty());

        producer.push_slice(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        assert!(!consumer.is_empty());

        let mut out = Vec::new();
        assert_eq!(consumer.drain_into(&mut out), 5);
        assert_eq!(out, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        assert!(consumer.is_empty());

        // Push across wrap-around boundary (indices 5..12 mod 8).
        producer.push_slice(&[6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
        out.clear();
        assert_eq!(consumer.drain_into(&mut out), 7);
        assert_eq!(out, vec![6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);

        // Overflow drops excess without corrupting earlier unread samples.
        producer.push_slice(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        assert_eq!(consumer.dropped(), 2);
        consumer.clear();
        assert!(consumer.is_empty());
        out.clear();
        assert_eq!(consumer.drain_into(&mut out), 0);
    }

    #[test]
    fn ring_downmixes_interleaved_stereo_without_allocation() {
        let (producer, mut consumer) = sample_ring_with_capacity(16);
        producer.push_interleaved_mono(&[1.0, -1.0, 0.5, 0.5, 0.25, 0.75], 2);
        let mut out = Vec::new();
        assert_eq!(consumer.drain_into(&mut out), 3);
        assert_eq!(out, vec![0.0, 0.5, 0.5]);
    }

    #[test]
    fn ring_spsc_concurrent_stress_preserves_every_sample_in_order() {
        let (producer, mut consumer) = sample_ring_with_capacity(1024);
        let total = 200_000usize;
        let producer_thread = thread::spawn(move || {
            let mut next = 0usize;
            let mut batch = [0.0_f32; 128];
            while next < total {
                let count = (total - next).min(batch.len());
                for (i, slot) in batch[..count].iter_mut().enumerate() {
                    *slot = (next + i) as f32;
                }
                let before_write = producer.ring.write.load(Ordering::Relaxed);
                producer.push_slice(&batch[..count]);
                let after_write = producer.ring.write.load(Ordering::Relaxed);
                let written = after_write.wrapping_sub(before_write);
                next += written;
                if written < count {
                    thread::yield_now();
                }
            }
        });

        let mut received = 0usize;
        let mut buf = Vec::with_capacity(1024);
        while received < total {
            buf.clear();
            let count = consumer.drain_into(&mut buf);
            for sample in &buf {
                assert_eq!(*sample, received as f32, "mismatch at sample {received}");
                received += 1;
            }
            if count == 0 {
                thread::yield_now();
            }
        }
        producer_thread.join().expect("producer thread panicked");
    }
}
