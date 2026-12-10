//! Timestamped process/thread identities used to avoid PID and TID reuse attribution.

use std::collections::HashMap;
use std::hash::Hash;

pub const PROCESS_LIFETIME_CAPACITY: usize = 100_000;
pub const THREAD_LIFETIME_CAPACITY: usize = 500_000;
pub const PENDING_PROCESS_END_CAPACITY: usize = 100_000;
pub const PENDING_THREAD_END_CAPACITY: usize = 500_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessLifetime {
    pub pid: u32,
    pub generation: u64,
    pub kernel_key: u64,
    pub start: i64,
    pub end: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadLifetime {
    pub tid: u32,
    pub pid: u32,
    pub generation: u64,
    pub start: i64,
    pub end: Option<i64>,
}

#[derive(Default, Debug)]
pub struct LifecycleTracker {
    processes: HashMap<u32, Vec<ProcessLifetime>>,
    threads: HashMap<u32, Vec<ThreadLifetime>>,
    pending_process_ends: HashMap<u32, Vec<i64>>,
    pending_thread_ends: HashMap<(u32, u32), Vec<i64>>,
    next_generation: u64,
    next_thread_generation: u64,
    process_lifetimes: usize,
    thread_lifetimes: usize,
    pending_process_end_records: usize,
    pending_thread_end_records: usize,
    process_drops: u64,
    thread_drops: u64,
}

impl LifecycleTracker {
    pub fn reset(&mut self) {
        self.processes.clear();
        self.threads.clear();
        self.pending_process_ends.clear();
        self.pending_thread_ends.clear();
        self.next_generation = 0;
        self.next_thread_generation = 0;
        self.process_lifetimes = 0;
        self.thread_lifetimes = 0;
        self.pending_process_end_records = 0;
        self.pending_thread_end_records = 0;
        self.process_drops = 0;
        self.thread_drops = 0;
    }

    pub fn process_start(&mut self, pid: u32, kernel_key: u64, timestamp: i64) -> Option<u64> {
        if pid == 0 || timestamp == 0 {
            return None;
        }
        if self.process_at(pid, timestamp).is_some() {
            return self
                .process_at(pid, timestamp)
                .map(|process| process.generation);
        }
        if let Some(prior) = self
            .processes
            .get_mut(&pid)
            .into_iter()
            .flatten()
            .filter(|process| process.start < timestamp && process.end.is_none())
            .max_by_key(|process| process.start)
        {
            prior.end = Some(timestamp);
        }
        if self.process_lifetimes >= PROCESS_LIFETIME_CAPACITY {
            self.process_drops += 1;
            return None;
        }
        let pending_end = take_pending_after(
            &mut self.pending_process_ends,
            pid,
            timestamp,
            &mut self.pending_process_end_records,
        );
        let next_start = self
            .processes
            .get(&pid)
            .into_iter()
            .flatten()
            .filter(|process| process.start > timestamp)
            .map(|process| process.start)
            .min();
        let end = min_end(pending_end, next_start);
        self.next_generation = self.next_generation.saturating_add(1).max(1);
        let generation = self.next_generation;
        self.processes
            .entry(pid)
            .or_default()
            .push(ProcessLifetime {
                pid,
                generation,
                kernel_key,
                start: timestamp,
                end,
            });
        self.processes
            .get_mut(&pid)
            .unwrap()
            .sort_by_key(|process| process.start);
        self.process_lifetimes += 1;
        Some(generation)
    }

    pub fn process_end(&mut self, pid: u32, timestamp: i64) -> Option<u64> {
        if pid == 0 || timestamp == 0 {
            return None;
        }
        if let Some(process) = self
            .processes
            .get_mut(&pid)
            .into_iter()
            .flatten()
            .filter(|process| process.start <= timestamp && process.end.is_none())
            .max_by_key(|process| process.start)
        {
            process.end = Some(timestamp);
            Some(process.generation)
        } else {
            if !record_pending(
                &mut self.pending_process_ends,
                pid,
                timestamp,
                &mut self.pending_process_end_records,
                PENDING_PROCESS_END_CAPACITY,
            ) {
                self.process_drops += 1;
            }
            None
        }
    }

    pub fn ended_generation_at(&self, pid: u32, timestamp: i64) -> Option<u64> {
        self.processes
            .get(&pid)?
            .iter()
            .rev()
            .find(|process| process.end == Some(timestamp))
            .map(|process| process.generation)
    }

    pub fn thread_start(&mut self, tid: u32, pid: u32, timestamp: i64) {
        if tid == 0 || pid == 0 || timestamp == 0 {
            return;
        }
        if self.thread_generation_at(tid, pid, timestamp).is_some() {
            return;
        }
        if let Some(prior) = self
            .threads
            .get_mut(&tid)
            .into_iter()
            .flatten()
            .filter(|thread| thread.start < timestamp && thread.end.is_none())
            .max_by_key(|thread| thread.start)
        {
            prior.end = Some(timestamp);
        }
        if self.thread_lifetimes >= THREAD_LIFETIME_CAPACITY {
            self.thread_drops += 1;
            return;
        }
        let pending_end = take_pending_after(
            &mut self.pending_thread_ends,
            (pid, tid),
            timestamp,
            &mut self.pending_thread_end_records,
        );
        let next_start = self
            .threads
            .get(&tid)
            .into_iter()
            .flatten()
            .filter(|thread| thread.pid == pid && thread.start > timestamp)
            .map(|thread| thread.start)
            .min();
        let end = min_end(pending_end, next_start);
        self.next_thread_generation = self.next_thread_generation.saturating_add(1).max(1);
        let generation = self.next_thread_generation;
        let lifetimes = self.threads.entry(tid).or_default();
        lifetimes.push(ThreadLifetime {
            tid,
            pid,
            generation,
            start: timestamp,
            end,
        });
        lifetimes.sort_by_key(|thread| thread.start);
        self.thread_lifetimes += 1;
    }

    pub fn thread_end(&mut self, tid: u32, pid: u32, timestamp: i64) {
        if tid == 0 || timestamp == 0 {
            return;
        }
        if let Some(thread) = self
            .threads
            .get_mut(&tid)
            .into_iter()
            .flatten()
            .filter(|thread| {
                (pid == 0 || thread.pid == pid) && thread.start <= timestamp && thread.end.is_none()
            })
            .max_by_key(|thread| thread.start)
        {
            thread.end = Some(timestamp);
        } else {
            if !record_pending(
                &mut self.pending_thread_ends,
                (pid, tid),
                timestamp,
                &mut self.pending_thread_end_records,
                PENDING_THREAD_END_CAPACITY,
            ) {
                self.thread_drops += 1;
            }
        }
    }

    pub fn identity_at(&self, tid: u32, timestamp: i64) -> Option<(u32, u64)> {
        let thread = self
            .threads
            .get(&tid)?
            .iter()
            .rev()
            .find(|thread| contains(thread.start, thread.end, timestamp))?;
        let process = self.process_at(thread.pid, timestamp)?;
        Some((process.pid, process.generation))
    }

    pub fn thread_generation_at(&self, tid: u32, pid: u32, timestamp: i64) -> Option<u64> {
        self.threads
            .get(&tid)?
            .iter()
            .rev()
            .find(|thread| thread.pid == pid && contains(thread.start, thread.end, timestamp))
            .map(|thread| thread.generation)
    }

    pub fn is_active_thread_lifetime(&self, tid: u32, pid: u32, generation: u64) -> bool {
        self.threads.get(&tid).is_some_and(|threads| {
            threads.iter().any(|thread| {
                thread.pid == pid && thread.generation == generation && thread.end.is_none()
            })
        })
    }

    pub fn process_generation_at(&self, pid: u32, timestamp: i64) -> Option<u64> {
        self.process_at(pid, timestamp)
            .map(|process| process.generation)
    }

    pub fn is_active_generation(&self, pid: u32, generation: u64) -> bool {
        self.processes.get(&pid).is_some_and(|processes| {
            processes
                .iter()
                .any(|process| process.generation == generation && process.end.is_none())
        })
    }

    pub fn lifetime_drops(&self) -> (u64, u64) {
        (self.process_drops, self.thread_drops)
    }

    pub fn record_counts(&self) -> (usize, usize, usize, usize) {
        (
            self.process_lifetimes,
            self.thread_lifetimes,
            self.pending_process_end_records,
            self.pending_thread_end_records,
        )
    }

    fn process_at(&self, pid: u32, timestamp: i64) -> Option<&ProcessLifetime> {
        self.processes
            .get(&pid)?
            .iter()
            .rev()
            .find(|process| contains(process.start, process.end, timestamp))
    }
}

fn take_pending_after<K: Copy + Eq + Hash>(
    pending: &mut HashMap<K, Vec<i64>>,
    key: K,
    timestamp: i64,
    count: &mut usize,
) -> Option<i64> {
    let result = pending
        .get_mut(&key)
        .and_then(|events| take_first_after(events, timestamp));
    if result.is_some() {
        *count = count.saturating_sub(1);
    }
    if pending.get(&key).is_some_and(Vec::is_empty) {
        pending.remove(&key);
    }
    result
}

fn record_pending<K: Copy + Eq + Hash>(
    pending: &mut HashMap<K, Vec<i64>>,
    key: K,
    timestamp: i64,
    count: &mut usize,
    capacity: usize,
) -> bool {
    if *count >= capacity {
        return false;
    }
    let events = pending.entry(key).or_default();
    events.push(timestamp);
    events.sort_unstable();
    *count += 1;
    true
}

fn take_first_after(events: &mut Vec<i64>, timestamp: i64) -> Option<i64> {
    let index = events.iter().position(|event| *event > timestamp)?;
    Some(events.remove(index))
}

fn min_end(left: Option<i64>, right: Option<i64>) -> Option<i64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(end), None) | (None, Some(end)) => Some(end),
        (None, None) => None,
    }
}

fn contains(start: i64, end: Option<i64>, timestamp: i64) -> bool {
    timestamp >= start && end.is_none_or(|end| timestamp < end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_and_tid_reuse_resolve_to_the_matching_lifecycle_interval() {
        let mut tracker = LifecycleTracker::default();
        let first = tracker.process_start(42, 0xAA, 10).unwrap();
        tracker.thread_start(7, 42, 11);
        tracker.thread_end(7, 42, 20);
        tracker.process_end(42, 21);
        let second = tracker.process_start(42, 0xBB, 30).unwrap();
        tracker.thread_start(7, 42, 31);

        assert_ne!(first, second);
        assert_eq!(tracker.identity_at(7, 15), Some((42, first)));
        assert_eq!(tracker.identity_at(7, 25), None);
        assert_eq!(tracker.identity_at(7, 35), Some((42, second)));
    }

    #[test]
    fn process_end_closes_identity_even_when_no_thread_end_arrives() {
        let mut tracker = LifecycleTracker::default();
        tracker.process_start(9, 0x99, 100).unwrap();
        tracker.thread_start(12, 9, 101);
        tracker.process_end(9, 200);
        assert_eq!(tracker.identity_at(12, 199), Some((9, 1)));
        assert_eq!(tracker.identity_at(12, 200), None);
    }

    #[test]
    fn late_lifecycle_events_reconcile_timestamps_without_guessing() {
        let mut tracker = LifecycleTracker::default();
        tracker.thread_end(7, 42, 50);
        tracker.process_end(42, 60);
        tracker.thread_start(7, 42, 20);
        tracker.process_start(42, 0xAA, 10);
        assert_eq!(tracker.identity_at(7, 49), Some((42, 1)));
        assert_eq!(tracker.identity_at(7, 50), None);
        assert_eq!(tracker.identity_at(7, 59), None);
        assert_eq!(tracker.ended_generation_at(42, 60), Some(1));
    }

    #[test]
    fn unknown_and_zero_timestamps_never_create_attribution() {
        let mut tracker = LifecycleTracker::default();
        assert_eq!(tracker.process_start(5, 0, 0), None);
        assert_eq!(tracker.process_end(5, 0), None);
        tracker.process_start(5, 0, 10);
        tracker.thread_start(6, 5, 11);
        tracker.thread_end(6, 5, 0);
        assert_eq!(tracker.identity_at(6, 0), None);
        assert_eq!(tracker.identity_at(99, 12), None);
    }

    #[test]
    fn unmatched_lifecycle_ends_obey_their_capacity() {
        let mut pending = HashMap::new();
        let mut count = 0;
        assert!(record_pending(&mut pending, 1, 10, &mut count, 2));
        assert!(record_pending(&mut pending, 2, 20, &mut count, 2));
        assert!(!record_pending(&mut pending, 3, 30, &mut count, 2));
        assert_eq!(count, 2);
        assert_eq!(pending.len(), 2);
        assert_eq!(take_pending_after(&mut pending, 1, 0, &mut count), Some(10));
        assert_eq!(count, 1);
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn duplicate_rundown_events_do_not_create_false_generations() {
        let mut tracker = LifecycleTracker::default();
        let process = tracker.process_start(12, 0x12, 100).unwrap();
        assert_eq!(tracker.process_start(12, 0x12, 100), Some(process));
        tracker.thread_start(13, 12, 101);
        let thread = tracker.thread_generation_at(13, 12, 101).unwrap();
        tracker.thread_start(13, 12, 101);
        assert_eq!(tracker.thread_generation_at(13, 12, 101), Some(thread));
        assert!(tracker.is_active_thread_lifetime(13, 12, thread));
        tracker.thread_end(13, 12, 102);
        assert!(!tracker.is_active_thread_lifetime(13, 12, thread));
    }
}
