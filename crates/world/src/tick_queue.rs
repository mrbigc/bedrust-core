use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockTickPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduledBlockTick {
    pub pos: BlockTickPos,
    pub execute_tick: u64,
    pub priority: i32,
}

impl Ord for ScheduledBlockTick {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by execute_tick, then higher priority first
        other
            .execute_tick
            .cmp(&self.execute_tick)
            .then_with(|| self.priority.cmp(&other.priority))
    }
}

impl PartialOrd for ScheduledBlockTick {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Bounded min-heap scheduler for delayed block updates (water flow, redstone, crop growth).
pub struct BlockTickQueue {
    heap: BinaryHeap<ScheduledBlockTick>,
    scheduled: HashSet<(BlockTickPos, u64)>,
    max_entries: usize,
}

impl BlockTickQueue {
    pub fn new(max_entries: usize) -> Self {
        Self {
            heap: BinaryHeap::new(),
            scheduled: HashSet::new(),
            max_entries: max_entries.max(1),
        }
    }

    /// Schedules a block tick if capacity permits and the same `(pos, execute_tick)` is not queued.
    pub fn schedule(&mut self, pos: BlockTickPos, execute_tick: u64, priority: i32) -> bool {
        if self.heap.len() >= self.max_entries {
            return false;
        }
        if !self.scheduled.insert((pos, execute_tick)) {
            return false;
        }
        self.heap.push(ScheduledBlockTick {
            pos,
            execute_tick,
            priority,
        });
        true
    }

    /// Pops up to `limit` scheduled ticks whose `execute_tick <= current_tick`.
    pub fn pop_due(&mut self, current_tick: u64, limit: usize) -> Vec<ScheduledBlockTick> {
        let mut out = Vec::new();
        while out.len() < limit {
            match self.heap.peek() {
                Some(top) if top.execute_tick <= current_tick => {
                    if let Some(entry) = self.heap.pop() {
                        self.scheduled.remove(&(entry.pos, entry.execute_tick));
                        out.push(entry);
                    }
                }
                _ => break,
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.heap.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_deduplicates_and_pops_due_ticks_in_order() {
        let mut q = BlockTickQueue::new(4);
        let p1 = BlockTickPos { x: 1, y: 4, z: 1 };
        let p2 = BlockTickPos { x: 2, y: 4, z: 2 };

        assert!(q.schedule(p2, 20, 0));
        assert!(q.schedule(p1, 10, 0));
        assert!(!q.schedule(p1, 10, 0)); // duplicate rejected
        assert_eq!(q.len(), 2);

        let due_10 = q.pop_due(10, 16);
        assert_eq!(due_10.len(), 1);
        assert_eq!(due_10[0].pos, p1);

        let due_25 = q.pop_due(25, 16);
        assert_eq!(due_25.len(), 1);
        assert_eq!(due_25[0].pos, p2);
        assert!(q.is_empty());
    }
}
