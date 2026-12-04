//! A longer chat history.
//!
//! Vanilla keeps 100 lines. This buffer keeps a configurable number and can stack a message
//! identical to the previous one (`message (x3)`) instead of repeating it.

use std::collections::VecDeque;

/// One stored message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<T> {
    /// The message.
    pub message: T,
    /// How many times it arrived in a row (1 when not stacked).
    pub count: u32,
}

/// Ring buffer of chat messages, newest last.
#[derive(Debug, Clone)]
pub struct ChatHistory<T> {
    entries: VecDeque<Entry<T>>,
    capacity: usize,
    stack_repeats: bool,
}

impl<T: PartialEq> ChatHistory<T> {
    /// A history keeping at most `capacity` messages (at least 1).
    pub fn new(capacity: usize, stack_repeats: bool) -> Self {
        let capacity = capacity.max(1);
        ChatHistory { entries: VecDeque::with_capacity(capacity.min(4096)), capacity, stack_repeats }
    }

    /// Adds a message. Returns its count (more than 1 if it was stacked onto the previous one).
    pub fn push(&mut self, message: T) -> u32 {
        if self.stack_repeats {
            if let Some(last) = self.entries.back_mut() {
                if last.message == message {
                    last.count = last.count.saturating_add(1);
                    return last.count;
                }
            }
        }
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry { message, count: 1 });
        1
    }

    /// Changes the capacity, dropping the oldest messages if needed.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    /// Number of stored messages.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Messages, oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Entry<T>> {
        self.entries.iter()
    }

    /// The `n`-th newest message (0 = newest).
    pub fn newest(&self, n: usize) -> Option<&Entry<T>> {
        self.entries.iter().rev().nth(n)
    }

    /// Removes everything.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_and_stacking() {
        let mut h = ChatHistory::new(3, true);
        for m in ["a", "b", "b", "b", "c", "d"] {
            h.push(m);
        }
        let v: Vec<_> = h.iter().map(|e| (e.message, e.count)).collect();
        assert_eq!(v, vec![("b", 3), ("c", 1), ("d", 1)]);
        assert_eq!(h.newest(0).map(|e| e.message), Some("d"));
        h.set_capacity(1);
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn no_stacking() {
        let mut h = ChatHistory::new(10, false);
        assert_eq!(h.push(1), 1);
        assert_eq!(h.push(1), 1);
        assert_eq!(h.len(), 2);
    }
}
