use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridPos {
    pub x: i32,
    pub z: i32,
}

#[derive(Copy, Clone, Eq, PartialEq)]
struct Node {
    f_score: i32,
    pos: GridPos,
}

impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| self.pos.x.cmp(&other.pos.x))
            .then_with(|| self.pos.z.cmp(&other.pos.z))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn manhattan(a: GridPos, b: GridPos) -> i32 {
    (a.x - b.x).abs() + (a.z - b.z).abs()
}

/// Bounded 4-neighbor A* grid pathfinder (enforces `max_expanded` node budget to prevent CPU DoS).
pub fn find_path<F>(
    start: GridPos,
    goal: GridPos,
    is_walkable: F,
    max_expanded: usize,
) -> Option<Vec<GridPos>>
where
    F: Fn(GridPos) -> bool,
{
    if start == goal {
        return Some(vec![start]);
    }
    if !is_walkable(goal) {
        return None;
    }

    let mut open = BinaryHeap::new();
    let mut came_from: HashMap<GridPos, GridPos> = HashMap::new();
    let mut g_score: HashMap<GridPos, i32> = HashMap::new();

    g_score.insert(start, 0);
    open.push(Node {
        f_score: manhattan(start, goal),
        pos: start,
    });

    let mut expanded = 0usize;
    while let Some(Node { pos: current, .. }) = open.pop() {
        if current == goal {
            let mut path = vec![current];
            let mut cur = current;
            while let Some(&prev) = came_from.get(&cur) {
                path.push(prev);
                cur = prev;
            }
            path.reverse();
            return Some(path);
        }

        expanded += 1;
        if expanded >= max_expanded {
            return None;
        }

        let cur_g = g_score[&current];
        let neighbors = [
            GridPos {
                x: current.x + 1,
                z: current.z,
            },
            GridPos {
                x: current.x - 1,
                z: current.z,
            },
            GridPos {
                x: current.x,
                z: current.z + 1,
            },
            GridPos {
                x: current.x,
                z: current.z - 1,
            },
        ];

        for next in neighbors {
            if !is_walkable(next) {
                continue;
            }
            let tentative_g = cur_g + 1;
            if tentative_g < *g_score.get(&next).unwrap_or(&i32::MAX) {
                came_from.insert(next, current);
                g_score.insert(next, tentative_g);
                open.push(Node {
                    f_score: tentative_g + manhattan(next, goal),
                    pos: next,
                });
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_shortest_path_around_wall_and_respects_budget() {
        // Wall at x=2, z in 0..=4 (gap at z=5)
        let walkable = |p: GridPos| !(p.x == 2 && (0..=4).contains(&p.z));
        let path = find_path(
            GridPos { x: 0, z: 2 },
            GridPos { x: 4, z: 2 },
            walkable,
            256,
        )
        .expect("path around wall must exist");
        assert_eq!(*path.first().unwrap(), GridPos { x: 0, z: 2 });
        assert_eq!(*path.last().unwrap(), GridPos { x: 4, z: 2 });
        assert!(path.iter().all(|&p| walkable(p)));

        // Unreachable goal with tiny budget returns None cleanly
        assert_eq!(
            find_path(
                GridPos { x: 0, z: 0 },
                GridPos { x: 50, z: 50 },
                |_| true,
                10
            ),
            None
        );
    }
}
