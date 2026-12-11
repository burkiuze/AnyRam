//! A fixed-capacity ring buffer: pushing beyond capacity evicts the oldest
//! element, so memory use is bounded no matter how long AnyRAM runs.

use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct RingBuffer<T> {
    buf: VecDeque<T>,
    capacity: usize,
}

impl<T> RingBuffer<T> {
    /// `capacity` is clamped to at least 1.
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            buf: VecDeque::with_capacity(capacity.min(4096)),
            capacity,
        }
    }

    /// Push an element, returning the evicted one if the buffer was full.
    pub fn push(&mut self, value: T) -> Option<T> {
        let evicted = if self.buf.len() == self.capacity {
            self.buf.pop_front()
        } else {
            None
        };
        self.buf.push_back(value);
        evicted
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn last(&self) -> Option<&T> {
        self.buf.back()
    }

    pub fn first(&self) -> Option<&T> {
        self.buf.front()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> + ExactSizeIterator {
        self.buf.iter()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// Change capacity, evicting the oldest elements if shrinking.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.buf.len() > self.capacity {
            self.buf.pop_front();
        }
    }

    /// Remove elements from the front while `pred` holds.
    pub fn drop_front_while(&mut self, mut pred: impl FnMut(&T) -> bool) {
        while self.buf.front().is_some_and(&mut pred) {
            self.buf.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_oldest() {
        let mut r = RingBuffer::new(3);
        assert_eq!(r.push(1), None);
        r.push(2);
        r.push(3);
        assert_eq!(r.push(4), Some(1));
        assert_eq!(r.iter().copied().collect::<Vec<_>>(), vec![2, 3, 4]);
        assert_eq!(r.len(), 3);
    }

    #[test]
    fn bounded_under_many_pushes() {
        let mut r = RingBuffer::new(10);
        for i in 0..100_000 {
            r.push(i);
        }
        assert_eq!(r.len(), 10);
        assert_eq!(r.first(), Some(&99_990));
    }

    #[test]
    fn shrink_and_drop_front() {
        let mut r = RingBuffer::new(5);
        for i in 0..5 {
            r.push(i);
        }
        r.set_capacity(2);
        assert_eq!(r.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
        r.drop_front_while(|v| *v < 4);
        assert_eq!(r.len(), 1);
        assert_eq!(RingBuffer::<u8>::new(0).capacity(), 1);
    }
}
