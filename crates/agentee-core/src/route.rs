//! What a router is asked for and what it hands back. The router itself is
//! `agentee_layout::negotiate`.

use crate::board::Board;
use crate::geom::P;
use crate::layout::{Layout, glob};
use serde::Serialize;

pub struct RouteOptions {
    pub nets: Vec<String>,
    pub layers: Vec<String>,
    pub grid: f64,
    pub via: Vec<String>,
    pub via_cost: f64,
    pub bend_cost: f64,
    pub via_in_pad: bool,
}

impl Default for RouteOptions {
    fn default() -> Self {
        RouteOptions {
            nets: Vec::new(),
            layers: Vec::new(),
            grid: 0.05,
            via: Vec::new(),
            via_cost: 3.0,
            bend_cost: 0.1,
            via_in_pad: false,
        }
    }
}

/// The nets that `patterns` ask a router for. A glob leaves the plane nets to their pour; only
/// its own name takes one. Without patterns it is every net.
pub fn wanted_nets(layout: &Layout, patterns: &[String]) -> Vec<usize> {
    let planes = crate::tie::plane_nets(layout);
    (0..layout.nets.len())
        .filter(|&n| {
            let name = &layout.nets[n].name;
            patterns.is_empty()
                || patterns.iter().any(|g| g == name)
                || (!planes.contains(&n) && patterns.iter().any(|g| glob(g, name)))
        })
        .collect()
}

/// What happens to the copper that the nets already have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldCopper {
    Keep,
    /// Only for a board with no more open connections than before.
    Replace,
    ReplaceAnyway,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoutedTrack {
    pub net: String,
    pub layer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    pub points: Vec<P>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoutedVia {
    pub net: String,
    pub at: P,
    pub via: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Unrouted {
    pub net: String,
    pub from: P,
    pub to: P,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RouteResult {
    pub connections: usize,
    pub routed: usize,
    pub tracks: Vec<RoutedTrack>,
    pub vias: Vec<RoutedVia>,
    pub failed: Vec<Unrouted>,
    #[serde(skip)]
    pub per_net: std::collections::HashMap<String, usize>,
}

pub fn drop_spare_vias(layout: &Layout, board: &Board, mut r: RouteResult) -> RouteResult {
    let mut with = layout.clone();
    let (old_tracks, old_vias) = (with.tracks.len(), with.vias.len());
    let net_of = |name: &str| layout.nets.iter().position(|n| n.name == name);
    let mut track_of = Vec::new();
    for (k, t) in r.tracks.iter().enumerate() {
        let Some(net) = net_of(&t.net) else { continue };
        with.tracks.push(crate::layout::Track {
            source: crate::layout::TrackSource::Generated,
            net,
            layer: t.layer.clone(),
            width: t.width.unwrap_or(layout.nets[net].width),
            points: t.points.clone(),
        });
        track_of.push(k);
    }
    let mut via_of = Vec::new();
    for (k, v) in r.vias.iter().enumerate() {
        let (Some(net), Some(spec)) = (net_of(&v.net), board.vias.iter().find(|s| s.name == v.via))
        else {
            continue;
        };
        with.vias.push(crate::layout::Via::of(spec, net, v.at, &layout.copper));
        via_of.push(k);
    }
    let pruned = crate::prune::prune(&with, &|k| k >= old_vias, &|k| k >= old_tracks);
    if pruned.vias.is_empty() {
        return r;
    }
    let gone_vias: Vec<usize> = pruned.vias.iter().map(|&k| via_of[k - old_vias]).collect();
    let gone_tracks: Vec<usize> = pruned.tracks.iter().map(|&k| track_of[k - old_tracks]).collect();
    let mut k = 0;
    r.vias.retain(|_| {
        k += 1;
        !gone_vias.contains(&(k - 1))
    });
    let mut k = 0;
    r.tracks.retain(|_| {
        k += 1;
        !gone_tracks.contains(&(k - 1))
    });
    r
}

/// The part of `a` to `b`, from 0 to 1, that runs along `c` to `d`.
fn shared_run(a: P, b: P, c: P, d: P) -> Option<(f64, f64)> {
    let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
    let len = ux.hypot(uy);
    if len < 1e-9 {
        return None;
    }
    let off = |p: P| ((p[0] - a[0]) * uy - (p[1] - a[1]) * ux).abs() / len;
    if off(c) > 1e-4 || off(d) > 1e-4 {
        return None;
    }
    let along = |p: P| ((p[0] - a[0]) * ux + (p[1] - a[1]) * uy) / (len * len);
    let (s, t) = (along(c), along(d));
    let (lo, hi) = (s.min(t).max(0.0), s.max(t).min(1.0));
    (hi > lo).then_some((lo, hi))
}

/// Cuts the new tracks where they lie on a track of their net that is as wide or wider, as two
/// connections do that leave a pad the same way. What is left still touches that track.
fn join_doubled(layout: &Layout, tracks: Vec<RoutedTrack>) -> Vec<RoutedTrack> {
    let width_of = |t: &RoutedTrack| {
        let net = layout.nets.iter().find(|n| n.name == t.net);
        t.width.or(net.map(|n| n.width)).unwrap_or(0.0)
    };
    let mut order: Vec<(f64, usize)> =
        tracks.iter().enumerate().map(|(k, t)| (width_of(t), k)).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut laid: Vec<(&str, &str, f64, P, P)> = layout
        .tracks
        .iter()
        .flat_map(|t| {
            let net = layout.nets[t.net].name.as_str();
            t.points.windows(2).map(move |w| (net, t.layer.as_str(), t.width, w[0], w[1]))
        })
        .collect();
    let mut out: Vec<(usize, RoutedTrack)> = Vec::new();
    for (width, k) in order {
        let t = &tracks[k];
        let mut runs: Vec<Vec<P>> = vec![Vec::new()];
        for w in t.points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = crate::geom::dist(a, b);
            let mut covered: Vec<(f64, f64)> = laid
                .iter()
                .filter(|(net, layer, wide, ..)| {
                    *net == t.net && *layer == t.layer && *wide >= width - 1e-9
                })
                .filter_map(|&(_, _, wide, c, d)| {
                    shared_run(a, b, c, d).filter(|(lo, hi)| (hi - lo) * len > wide)
                })
                .collect();
            covered.sort_by(|x, y| x.0.total_cmp(&y.0));
            let at = |s: f64| match s {
                0.0 => a,
                1.0 => b,
                _ => [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s],
            };
            let mut from = 0.0;
            for (lo, hi) in covered.into_iter().chain([(1.0, 1.0)]) {
                if lo > from {
                    if let Some(run) = runs.last_mut() {
                        if run.is_empty() {
                            run.push(at(from));
                        }
                        run.push(at(lo));
                    }
                }
                if hi > lo {
                    runs.push(Vec::new());
                }
                from = from.max(hi);
            }
        }
        laid.extend(
            t.points.windows(2).map(|w| (t.net.as_str(), t.layer.as_str(), width, w[0], w[1])),
        );
        if runs.len() == 1 {
            out.push((k, t.clone()));
            continue;
        }
        out.extend(
            runs.into_iter()
                .filter(|run| run.len() > 1)
                .map(|points| (k, RoutedTrack { points, ..t.clone() })),
        );
    }
    out.sort_by_key(|(k, _)| *k);
    out.into_iter().map(|(_, t)| t).collect()
}

pub fn hold_to_rules(layout: &Layout, board: &Board, mut r: RouteResult) -> RouteResult {
    r.tracks = join_doubled(layout, std::mem::take(&mut r.tracks));
    let fixed: Vec<crate::layout::Via> = layout
        .vias
        .iter()
        .filter(|v| !matches!(v.source, crate::layout::ViaSource::Stitch(_)))
        .cloned()
        .collect();
    let world = crate::drc::Ctx::new(
        board,
        &layout.copper,
        &layout.outline,
        &layout.board_cutouts,
        &layout.parts,
        &layout.tracks,
        &fixed,
        &[],
        &layout.nets,
    )
    .with_keepouts(&layout.keepouts);
    let base = crate::rules::Placed::new(&world);
    let mut kept = crate::rules::Plan::default();
    let mut nets: Vec<String> = Vec::new();
    for n in r.tracks.iter().map(|t| &t.net).chain(r.vias.iter().map(|v| &v.net)) {
        if !nets.contains(n) {
            nets.push(n.clone());
        }
    }
    let mut drop_tracks = vec![false; r.tracks.len()];
    let mut drop_vias = vec![false; r.vias.len()];
    for name in nets {
        let Some(net) = layout.nets.iter().position(|n| n.name == name) else { continue };
        let mut pieces: Vec<Piece> = Vec::new();
        for (k, t) in r.tracks.iter().enumerate().filter(|(_, t)| t.net == name) {
            pieces.push(Piece::Track(
                k,
                crate::layout::Track {
                    source: crate::layout::TrackSource::Generated,
                    net,
                    layer: t.layer.clone(),
                    width: t.width.unwrap_or(layout.nets[net].width),
                    points: t.points.clone(),
                },
            ));
        }
        for (k, v) in r.vias.iter().enumerate().filter(|(_, v)| v.net == name) {
            match board.vias.iter().find(|s| s.name == v.via) {
                Some(spec) => pieces
                    .push(Piece::Via(k, crate::layout::Via::of(spec, net, v.at, &layout.copper))),
                None => drop_vias[k] = true,
            }
        }
        let mut first: Option<crate::rules::Violation> = None;
        let mut dropped = Vec::new();
        admit(&base, &mut kept, &pieces, &mut dropped, &mut first);
        if dropped.is_empty() {
            continue;
        }
        for &i in &dropped {
            match &pieces[i] {
                Piece::Track(k, _) => drop_tracks[*k] = true,
                Piece::Via(k, _) => drop_vias[*k] = true,
            }
        }
        let at = match &pieces[dropped[0]] {
            Piece::Track(_, t) => (t.points[0], *t.points.last().unwrap_or(&t.points[0])),
            Piece::Via(_, v) => (v.at, v.at),
        };
        let reason = match first {
            Some(v) => format!(
                "the route broke [{}]: {} is {:.3} mm from {}, needs {:.3} mm; {} of its {} new tracks and vias were dropped",
                v.rule,
                v.subject,
                v.gap,
                v.other,
                v.need,
                dropped.len(),
                pieces.len()
            ),
            None => "a via of an unknown type was dropped".to_string(),
        };
        r.failed.push(Unrouted { net: name.clone(), from: at.0, to: at.1, reason });
        if dropped.len() == pieces.len() {
            let lost = r.per_net.remove(&name).unwrap_or(1);
            r.routed = r.routed.saturating_sub(lost);
        } else {
            r.routed = r.routed.saturating_sub(1);
        }
    }
    let mut k = 0;
    r.tracks.retain(|_| {
        k += 1;
        !drop_tracks[k - 1]
    });
    let mut k = 0;
    r.vias.retain(|_| {
        k += 1;
        !drop_vias[k - 1]
    });
    r
}

enum Piece {
    Track(usize, crate::layout::Track),
    Via(usize, crate::layout::Via),
}

fn plan_of(pieces: &[Piece], which: &[usize]) -> crate::rules::Plan {
    let mut plan = crate::rules::Plan::default();
    for &i in which {
        match &pieces[i] {
            Piece::Track(_, t) => plan.tracks.push(t.clone()),
            Piece::Via(_, v) => plan.vias.push(v.clone()),
        }
    }
    plan
}

fn admit(
    base: &crate::rules::Placed,
    kept: &mut crate::rules::Plan,
    pieces: &[Piece],
    dropped: &mut Vec<usize>,
    first: &mut Option<crate::rules::Violation>,
) {
    let all: Vec<usize> = (0..pieces.len()).collect();
    split(base, kept, pieces, &all, dropped, first);
    dropped.sort_unstable();
}

fn split(
    base: &crate::rules::Placed,
    kept: &mut crate::rules::Plan,
    pieces: &[Piece],
    which: &[usize],
    dropped: &mut Vec<usize>,
    first: &mut Option<crate::rules::Violation>,
) {
    if which.is_empty() {
        return;
    }
    let plan = plan_of(pieces, which);
    match crate::rules::legal(&crate::rules::Planned::after(base, kept, plan.clone())) {
        Ok(()) => kept.extend(plan),
        Err(broken) if which.len() == 1 => {
            dropped.push(which[0]);
            if first.is_none() {
                *first = broken.into_iter().next();
            }
        }
        Err(_) => {
            let (a, b) = which.split_at(which.len() / 2);
            split(base, kept, pieces, a, dropped, first);
            split(base, kept, pieces, b, dropped, first);
        }
    }
}
