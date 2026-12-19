//! Streaming lane layout. The frontier survives across page boundaries.
use git_model::Commit;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub a: usize,
    pub b: usize,
    pub color: usize,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub lane: usize,
    pub color: usize,
    pub top: Vec<Segment>,
    pub bottom: Vec<Segment>,
}
#[derive(Clone, Default)]
pub struct Graph {
    lanes: Vec<(String, usize)>,
    next: usize,
}
impl Graph {
    pub fn advance(&mut self, commit: &Commit) -> Row {
        let lane = self
            .lanes
            .iter()
            .position(|(key, _)| key == &commit.id)
            .unwrap_or(self.lanes.len());
        let mut row = Row {
            lane,
            top: Vec::with_capacity(self.lanes.len()),
            bottom: Vec::with_capacity(self.lanes.len() + commit.parents.len()),
            ..Default::default()
        };
        for (i, (_, color)) in self.lanes.iter().enumerate() {
            row.top.push(Segment {
                a: i,
                b: i,
                color: *color,
            });
        }
        if lane == self.lanes.len() {
            row.color = self.next;
            self.next += 1
        } else {
            row.color = self.lanes[lane].1
        }
        // Long first-parent runs do not need to rebuild the frontier.
        if lane < self.lanes.len()
            && commit.parents.len() == 1
            && !self.lanes.iter().any(|(id, _)| id == &commit.parents[0])
        {
            self.lanes[lane].0.clone_from(&commit.parents[0]);
            row.bottom.clone_from(&row.top);
            return row;
        }
        let mut after: Vec<_> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != lane)
            .map(|(i, (_, color))| (i, *color))
            .collect();
        if lane < self.lanes.len() {
            self.lanes.remove(lane);
        }
        for (n, p) in commit.parents.iter().enumerate() {
            if self.lanes.iter().any(|(id, _)| id == p) {
                continue;
            }
            let index = (lane + n).min(self.lanes.len());
            let color = if n == 0 {
                row.color
            } else {
                self.next += 1;
                self.next - 1
            };
            self.lanes.insert(index, (p.clone(), color));
            after.insert(index, (lane, color));
        }
        for (i, (a, color)) in after.into_iter().enumerate() {
            row.bottom.push(Segment { a, b: i, color })
        }
        for p in &commit.parents {
            if let Some(b) = self.lanes.iter().position(|(id, _)| id == p)
                && !row.bottom.iter().any(|s| s.a == lane && s.b == b)
            {
                row.bottom.push(Segment {
                    a: lane,
                    b,
                    color: row.color,
                });
            }
        }
        row
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_frontier() {
        let mut g = Graph::default();
        let mut row = |id: &str, parents: &str| {
            g.advance(&Commit {
                id: id.into(),
                parents: parents.split_whitespace().map(String::from).collect(),
                ..Default::default()
            })
        };
        assert_eq!(row("d", "b c").bottom.len(), 2);
        assert_eq!(row("c", "a").lane, 1);
        assert_eq!(row("b", "a").bottom.len(), 2);
        let last = row("a", "");
        assert_eq!(last.top.len(), 1);
        assert!(last.bottom.is_empty());
    }
}
