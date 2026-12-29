//! Cuts back tracks whose end runs along other copper of their net. Two tracks can each lie on the
//! end of the other, so this is done once, on the final copper, and a cut that would leave the net
//! in more pieces is not made.

use super::conn::{Islands, Item, NetCopper, track_items};
use super::grid::Shape;
use super::rules::Rules;
use super::soft::Piece;
use agentee_core::geom::{self, P};
use agentee_core::layout::Layout;

pub fn loose_ends(
    layout: &Layout,
    islands: &Islands,
    rules: &Rules,
    copper: &NetCopper,
    pieces: &mut [Piece],
) {
    let apart = |pieces: &[Piece]| {
        let tracks = pieces.iter().flat_map(|p| &p.tracks);
        let vias = pieces.iter().flat_map(|p| &p.vias).map(|&(at, k)| {
            let o = &rules.vias[k];
            Item::Via { at, r: o.r, hole: o.hole, layers: o.layers.clone() }
        });
        let new = tracks.flat_map(|r| track_items(r.layer, &r.points, r.width)).chain(vias);
        copper.with(layout, islands, new.collect()).pieces().len()
    };
    let mut before = None;
    for i in 0..pieces.len() {
        for (track, front) in [(pieces[i].loose.front, true), (pieces[i].loose.back, false)] {
            let Some(t) = track else { continue };
            while let Some(shorter) = without_end(copper, pieces, (i, t), front) {
                let whole = *before.get_or_insert_with(|| apart(pieces));
                let old = std::mem::replace(&mut pieces[i].tracks[t].points, shorter);
                if apart(pieces) > whole {
                    pieces[i].tracks[t].points = old;
                    break;
                }
            }
        }
    }
}

/// The points of a track without its first or last one, if the next one is on other copper too.
fn without_end(
    copper: &NetCopper,
    pieces: &[Piece],
    (i, t): (usize, usize),
    front: bool,
) -> Option<Vec<P>> {
    let r = &pieces[i].tracks[t];
    let n = r.points.len();
    if n < 3 {
        return None;
    }
    let next = r.points[if front { 1 } else { n - 2 }];
    let on =
        |a: P, b: P, half: f64| geom::point_segment_distance(next, a, b) < r.width / 2.0 + half;
    let old = copper.items.iter().any(|it| match it {
        Item::Seg { layer, shape: Shape::Seg(a, b, half) } => {
            *layer == r.layer && on(*a, *b, *half)
        }
        _ => false,
    });
    let new =
        pieces.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, p)| &p.tracks).any(|o| {
            o.layer == r.layer && o.points.windows(2).any(|w| on(w[0], w[1], o.width / 2.0))
        });
    (old || new).then(|| if front { r.points[1..].to_vec() } else { r.points[..n - 1].to_vec() })
}

#[cfg(test)]
mod tests {
    use super::super::soft::{Loose, Run};
    use super::super::{Base, Options};
    use super::*;

    #[test]
    fn two_tracks_on_the_end_of_each_other_are_not_both_cut() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
        let p = agentee_core::Project::load(&dir).unwrap();
        let mut layout = p.layouts[0].item.clone();
        layout.tracks.clear();
        layout.vias.clear();
        let base = Base::new(&layout, &p.boards[0].item, &Options::default()).unwrap();
        let copper = base
            .nets
            .iter()
            .filter_map(|&n| base.copper(&layout, n))
            .find(|c| c.pieces().len() == 2)
            .unwrap();
        let (a, b) = (copper.pieces()[0], copper.pieces()[1]);
        // Away from the pads, so that the two pads are joined only by what both tracks share.
        let (c, d) = ([a[0], a[1] + 40.0], [b[0], b[1] + 40.0]);
        let track = |points: Vec<P>, loose| Piece {
            tracks: vec![Run { layer: 0, points, width: 0.2, neck: false }],
            loose,
            ..Default::default()
        };
        let mut pieces = vec![
            track(vec![a, c, d], Loose { front: None, back: Some(0) }),
            track(vec![c, d, b], Loose { front: Some(0), back: None }),
        ];
        loose_ends(&layout, &base.islands, &base.rules, &copper, &mut pieces);
        let points: Vec<usize> = pieces.iter().map(|p| p.tracks[0].points.len()).collect();
        assert_eq!(points, [2, 3], "one of the two keeps the shared part");
    }
}
