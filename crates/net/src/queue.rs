use std::collections::VecDeque;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueFullError {
    pub capacity: usize,
}

impl fmt::Display for QueueFullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "bounded packet queue is full (capacity={})",
            self.capacity
        )
    }
}

impl std::error::Error for QueueFullError {}

/// Explicitly bounded FIFO packet queue.
/// Enforces bedrust-core's "no unbounded queues" engineering guardrail.
#[derive(Debug)]
pub struct BoundedPacketQueue<T> {
    items: VecDeque<T>,
    capacity: usize,
    dropped_count: u64,
}

impl<T> BoundedPacketQueue<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        assert!(capacity > 0, "BoundedPacketQueue capacity must be > 0");
        Self {
            items: VecDeque::with_capacity(capacity.min(1024)),
            capacity,
            dropped_count: 0,
        }
    }

    pub fn push(&mut self, item: T) -> Result<(), QueueFullError> {
        if self.items.len() >= self.capacity {
            self.dropped_count = self.dropped_count.saturating_add(1);
            return Err(QueueFullError {
                capacity: self.capacity,
            });
        }
        self.items.push_back(item);
        Ok(())
    }

    pub fn pop(&mut self) -> Option<T> {
        self.items.pop_front()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_capacity_and_fifo_order() {
        let mut q = BoundedPacketQueue::with_capacity(2);
        q.push(10).unwrap();
        q.push(20).unwrap();
        assert_eq!(q.push(30), Err(QueueFullError { capacity: 2 }));
        assert_eq!(q.dropped_count(), 1);
        assert_eq!(q.pop(), Some(10));
        q.push(30).unwrap();
        assert_eq!(q.pop(), Some(20));
        assert_eq!(q.pop(), Some(30));
        assert_eq!(q.pop(), None);
    }
}
