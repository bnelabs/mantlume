use super::{Extent, Feature};
use std::ops::Range;

const LEAF_SIZE: usize = 16;

/// A median-split bounding-volume tree. Large or overlapping features occupy
/// one leaf each, regardless of how many map cells their bounds would cover.
pub(super) struct SpatialIndex {
    order: Vec<usize>,
    nodes: Vec<Node>,
}

struct Node {
    bounds: Extent,
    children: Children,
}

enum Children {
    Leaf(Range<usize>),
    Pair(usize, usize),
}

impl SpatialIndex {
    pub(super) fn build(features: &[Feature]) -> Self {
        let mut order: Vec<_> = features
            .iter()
            .enumerate()
            .filter(|(_, feature)| !feature.parts.is_empty())
            .map(|(index, _)| index)
            .collect();
        let mut nodes = Vec::new();
        if !order.is_empty() {
            Self::subdivide(features, &mut order, 0, &mut nodes);
        }
        Self { order, nodes }
    }

    fn subdivide(
        features: &[Feature],
        order: &mut [usize],
        offset: usize,
        nodes: &mut Vec<Node>,
    ) -> usize {
        let center = |index: usize| {
            let extent = features[index].extent;
            (
                extent.west.midpoint(extent.east),
                extent.south.midpoint(extent.north),
            )
        };
        let mut bounds = Extent::empty();
        let mut centers = Extent::empty();
        for &index in order.iter() {
            bounds.extend(features[index].extent);
            let (lon, lat) = center(index);
            centers.add(lon, lat);
        }
        let children = if order.len() <= LEAF_SIZE {
            Children::Leaf(offset..offset + order.len())
        } else {
            let use_longitude = centers.east - centers.west >= centers.north - centers.south;
            let coordinate = |index| {
                let (lon, lat) = center(index);
                if use_longitude { lon } else { lat }
            };
            let midpoint = order.len() / 2;
            order.select_nth_unstable_by(midpoint, |&a, &b| {
                coordinate(a)
                    .total_cmp(&coordinate(b))
                    .then_with(|| a.cmp(&b))
            });
            let (left, right) = order.split_at_mut(midpoint);
            Children::Pair(
                Self::subdivide(features, left, offset, nodes),
                Self::subdivide(features, right, offset + midpoint, nodes),
            )
        };
        let index = nodes.len();
        nodes.push(Node { bounds, children });
        index
    }

    pub(super) fn candidates(&self, views: &[Extent]) -> Vec<usize> {
        let mut candidates = Vec::new();
        if let Some(root) = self.nodes.len().checked_sub(1) {
            self.collect(root, views, &mut candidates);
        }
        candidates.sort_unstable();
        candidates
    }

    fn collect(&self, index: usize, views: &[Extent], candidates: &mut Vec<usize>) {
        let node = &self.nodes[index];
        if !views.iter().any(|view| node.bounds.intersects(*view)) {
            return;
        }
        match &node.children {
            Children::Leaf(range) => candidates.extend_from_slice(&self.order[range.clone()]),
            Children::Pair(left, right) => {
                self.collect(*left, views, candidates);
                self.collect(*right, views, candidates);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::Part;

    #[test]
    fn dense_region_queries_keep_source_order_and_unique_candidates() {
        let features: Vec<_> = (0..2048)
            .map(|index| {
                let west = f64::from((257 * index) % 2048) / 2048.0;
                let extent = Extent {
                    west,
                    east: west,
                    south: 0.0,
                    north: 0.0,
                };
                Feature {
                    id: index,
                    #[cfg(target_os = "macos")]
                    color: [0; 3],
                    extent,
                    attributes: 0..0,
                    parts: vec![Part {
                        group: 0,
                        extent,
                        count: 1,
                        start: 0,
                    }],
                }
            })
            .collect();
        let index = SpatialIndex::build(&features);
        let views = [
            Extent {
                west: 0.5,
                east: 0.505,
                south: -1.0,
                north: 1.0,
            },
            Extent {
                west: 0.502,
                east: 0.510,
                south: 0.0,
                north: 0.0,
            },
        ];
        let candidates = index.candidates(&views);
        assert!(
            candidates.len() < 64,
            "queried {} features",
            candidates.len()
        );
        let intersects =
            |feature: &Feature| views.iter().any(|view| feature.extent.intersects(*view));
        let expected: Vec<_> = features
            .iter()
            .filter(|feature| intersects(feature))
            .map(|feature| feature.id)
            .collect();
        let matches: Vec<_> = candidates
            .into_iter()
            .map(|i| &features[i])
            .filter(|feature| intersects(feature))
            .map(|feature| feature.id)
            .collect();
        assert_eq!(matches, expected);
    }
}
