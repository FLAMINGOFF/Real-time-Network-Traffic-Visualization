use crate::layout::{NgAppSlot, NgStarEdge, NgStarEntity};
use foldhash::HashMap;
use std::f32::consts::TAU;
use xxhash_rust::xxh64::xxh64;
type Point = [f32; 3];
const MIN_DISTANCE: f32 = 0.045;
#[derive(Default)]
pub(crate) struct StarLayout {
    apps: HashMap<u32, (Point, u64)>,
    entities: HashMap<u64, (Point, u64)>,
}
fn h(id: u64, seed: u64) -> f32 {
    ((xxh64(&id.to_le_bytes(), seed) >> 40) as f32) / 16_777_216.0
}
fn smooth<K: std::hash::Hash + Eq>(
    history: &mut HashMap<K, (Point, u64)>,
    key: K,
    target: Point,
    now: u64,
) -> Point {
    let entry = history.entry(key).or_insert((target, now));
    entry.1 = now;
    for (pos, value) in entry.0.iter_mut().zip(target) {
        *pos += 0.25 * (value - *pos);
    }
    entry.0
}
impl StarLayout {
    pub(crate) fn update(
        &mut self,
        now: u64,
        apps: &mut [NgAppSlot],
        hashes: &[u64],
        entities: &mut [NgStarEntity],
        edges: &[NgStarEdge],
    ) {
        self.apps
            .retain(|_, (_, last)| now.saturating_sub(*last) <= 10_000_000);
        self.entities
            .retain(|_, (_, last)| now.saturating_sub(*last) <= 10_000_000);
        let mut active = vec![false; apps.len()];
        for e in edges {
            active[e.app_slot as usize] = true;
        }
        let mut ring: Vec<_> = hashes
            .iter()
            .enumerate()
            .filter(|(i, _)| active[*i])
            .map(|(i, &hash)| (i, h(hash, 0) * TAU))
            .collect();
        ring.sort_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then(apps[a.0].app_id.cmp(&apps[b.0].app_id))
        });
        if ring.len() > 1 {
            let gap = 8.0f32.to_radians().min(TAU / ring.len() as f32);
            for _ in 0..16 {
                let mut changed = false;
                for i in 0..ring.len() {
                    let j = (i + 1) % ring.len();
                    let d = ring[j].1 - ring[i].1 + if j == 0 { TAU } else { 0.0 };
                    if d < gap {
                        let push = (gap - d) * 0.5;
                        ring[i].1 -= push;
                        ring[j].1 += push;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        let mut anchors = vec![[0.0; 3]; apps.len()];
        let mut angles = vec![0.0; apps.len()];
        for (slot, angle) in ring {
            // Frame bytes are replayed on both Intel and Apple Silicon.
            let (sin, cos) = libm::sincosf(angle);
            let p = [0.55 * cos, 0.55 * sin, 0.0];
            anchors[slot] = p;
            angles[slot] = angle;
            apps[slot].star_pos = smooth(&mut self.apps, apps[slot].app_id, p, now);
        }
        let mut weighted = vec![(0usize, 0usize, 0.0f32, 0.0f32, 0.0f32); entities.len()];
        for edge in edges {
            let app = edge.app_slot as usize;
            let w = (edge.up_bps + edge.down_bps + 1.0).sqrt();
            let sum = &mut weighted[edge.entity_index as usize];
            sum.0 += 1;
            sum.1 = app;
            sum.2 += w;
            sum.3 += anchors[app][0] * w;
            sum.4 += anchors[app][1] * w;
        }
        let mut positions: Vec<_> = entities
            .iter()
            .zip(weighted)
            .map(|(ent, (degree, app, w, x, y))| {
                let id = ent.id;
                let z = (h(id, 3) - 0.5) * 0.1;
                if degree == 1 {
                    let a = angles[app] + (h(id, 1) - 0.5) * 0.7;
                    let r = 0.75 + 0.35 * h(id, 2);
                    let (s, c) = libm::sincosf(a);
                    [r * c, r * s, z]
                } else if w > 0.0 {
                    [
                        0.6 * x / w + (h(id, 1) - 0.5) * 0.06,
                        0.6 * y / w + (h(id, 2) - 0.5) * 0.06,
                        z,
                    ]
                } else {
                    [0.0, 0.0, z]
                }
            })
            .collect();
        let mut order: Vec<_> = (0..entities.len()).collect();
        order.sort_unstable_by_key(|&i| entities[i].id);
        // The app ring has radius 0.55 and single-app entities lie within
        // 1.10. Saturated boundary cells also support any later displacement.
        const WIDTH: usize = 64;
        const NONE: u16 = u16::MAX;
        fn cell(p: Point) -> usize {
            let index = |x: f32| {
                ((x / MIN_DISTANCE).floor() as i32 + WIDTH as i32 / 2).clamp(1, WIDTH as i32 - 2)
                    as usize
            };
            index(p[0]) + WIDTH * index(p[1])
        }
        let mut heads = vec![NONE; WIDTH * WIDTH];
        let mut tails = vec![NONE; WIDTH * WIDTH];
        let mut next = vec![NONE; entities.len()];
        for _ in 0..8 {
            heads.fill(NONE);
            next.fill(NONE);
            let mut overlap = false;
            for &i in &order {
                let start = cell(positions[i]) - WIDTH - 1;
                for row in [start, start + WIDTH, start + 2 * WIDTH] {
                    for &head in &heads[row..row + 3] {
                        let mut neighbor = head;
                        while neighbor != NONE {
                            let j = usize::from(neighbor);
                            neighbor = next[j];
                            let x = positions[i][0] - positions[j][0];
                            let y = positions[i][1] - positions[j][1];
                            let z = positions[i][2] - positions[j][2];
                            let squared = x * x + y * y + z * z;
                            if squared >= MIN_DISTANCE * MIN_DISTANCE {
                                continue;
                            }
                            let d = squared.sqrt();
                            let direction = if d > 0.000001 {
                                [x / d, y / d, z / d]
                            } else {
                                let (s, c) = libm::sincosf(TAU * h(entities[i].id, 4));
                                [c, s, 0.0]
                            };
                            let shift = 0.5 * (MIN_DISTANCE - d);
                            for (axis, unit) in direction.into_iter().enumerate() {
                                positions[i][axis] += shift * unit;
                                positions[j][axis] -= shift * unit;
                            }
                            overlap = true;
                        }
                    }
                }
                let idx = cell(positions[i]);
                if heads[idx] == NONE {
                    heads[idx] = i as u16;
                } else {
                    next[usize::from(tails[idx])] = i as u16;
                }
                tails[idx] = i as u16;
            }
            if !overlap {
                break;
            }
        }
        for (e, p) in entities.iter_mut().zip(positions) {
            if !self.entities.contains_key(&e.id) {
                e.flags |= 2;
            }
            e.pos = smooth(&mut self.entities, e.id, p, now);
        }
    }
}
