//! What a router is asked for and what it hands back. The router itself is
//! `agentee_layout::negotiate`.

use crate::board::Board;
use crate::geom::P;
use crate::layout::{Layout, LayoutNet, Track, glob};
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
/// its own name takes one.
pub fn wanted_nets(layout: &Layout, patterns: &[String]) -> Vec<usize> {
    let planes = crate::tie::plane_nets(layout);
    (0..layout.nets.len())
        .filter(|&n| {
            let name = &layout.nets[n].name;
            patterns.iter().any(|g| g == name)
                || (!planes.contains(&n) && patterns.iter().any(|g| glob(g, name)))
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct RoutedTrack {
    pub net: String,
    pub layer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    pub points: Vec<P>,
}

impl RoutedTrack {
    /// How wide it is, given the nets of the layout it was routed in.
    pub fn width_in(&self, nets: &[LayoutNet]) -> f64 {
        self.width.unwrap_or_else(|| {
            let net = nets.iter().find(|n| n.name == self.net);
            net.expect("a track is routed for a net of its layout").width_on(&self.layer)
        })
    }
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

/// New copper, and why some connections did not get any. How many connections the copper makes is
/// not said here, since every step that adds or drops some would have to keep the number right:
/// `agentee_layout::negotiate::Base::measure` works it out at the end.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub tracks: Vec<RoutedTrack>,
    pub vias: Vec<RoutedVia>,
    pub failed: Vec<Unrouted>,
}

pub fn drop_spare_vias(layout: &Layout, board: &Board, mut r: Drawn) -> Drawn {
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
            width: t.width_in(&layout.nets),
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

/// The parts of a track that do not lie on copper of its net that is as wide or wider, or `None`
/// if it lies on none for longer than that copper is wide. Two connections that leave a pad the
/// same way lie on each other so. What is left still touches that copper.
fn uncovered(t: &Track, laid: &[Track]) -> Option<Vec<Vec<P>>> {
    let mut runs: Vec<Vec<P>> = vec![Vec::new()];
    for w in t.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = crate::geom::dist(a, b);
        let mut covered: Vec<(f64, f64)> = laid
            .iter()
            .filter(|o| o.net == t.net && o.layer == t.layer && o.width >= t.width - 1e-9)
            .flat_map(|o| o.points.windows(2).map(|w| (w[0], w[1], o.width)))
            .filter_map(|(c, d, wide)| {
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
            if (lo - from) * len > 1e-6
                && let Some(run) = runs.last_mut()
            {
                if run.is_empty() {
                    run.push(at(from));
                }
                run.push(at(lo));
            }
            if hi > lo {
                runs.push(Vec::new());
            }
            from = from.max(hi);
        }
    }
    (runs.len() > 1).then(|| runs.into_iter().filter(|run| run.len() > 1).collect())
}

/// Drops the new tracks and vias that break a rule. A track that lies on copper of its net keeps
/// the parts that do not.
pub fn hold_to_rules(layout: &Layout, board: &Board, mut r: Drawn) -> Drawn {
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
    let mut parts: Vec<RoutedTrack> = Vec::new();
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
                    width: t.width_in(&layout.nets),
                    points: t.points.clone(),
                },
            ));
        }
        let width = |p: &Piece| if let Piece::Track(_, t) = p { t.width } else { 0.0 };
        pieces.sort_by(|a, b| width(b).total_cmp(&width(a)));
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
        let mut laid: Vec<Track> = layout.tracks.iter().filter(|t| t.net == net).cloned().collect();
        laid.extend(pieces.iter().enumerate().filter(|(i, _)| !dropped.contains(i)).filter_map(
            |(_, p)| {
                if let Piece::Track(_, t) = p { Some(t.clone()) } else { None }
            },
        ));
        dropped.retain(|&i| {
            let Piece::Track(k, t) = &pieces[i] else { return true };
            let Some(runs) = uncovered(t, &laid) else { return true };
            let rest: Vec<Piece> = runs
                .into_iter()
                .map(|points| Piece::Track(*k, Track { points, ..t.clone() }))
                .collect();
            let (mut lost, mut why) = (Vec::new(), None);
            admit(&base, &mut kept, &rest, &mut lost, &mut why);
            for (j, p) in rest.iter().enumerate() {
                if let Piece::Track(k, t) = p
                    && !lost.contains(&j)
                {
                    parts.push(RoutedTrack { points: t.points.clone(), ..r.tracks[*k].clone() });
                    laid.push(t.clone());
                }
            }
            if why.is_some() {
                first = why;
            }
            !lost.is_empty()
        });
        if dropped.is_empty() {
            continue;
        }
        let at = match &pieces[dropped[0]] {
            Piece::Track(_, t) => (t.points[0], *t.points.last().unwrap_or(&t.points[0])),
            Piece::Via(_, v) => (v.at, v.at),
        };
        let reason = match first {
            Some(v) => format!(
                "the route broke [{}]: {}; {} of its {} new tracks and vias were dropped",
                v.rule,
                what_broke(&v),
                dropped.len(),
                pieces.len()
            ),
            None => "a via of an unknown type was dropped".to_string(),
        };
        r.failed.push(Unrouted { net: name.clone(), from: at.0, to: at.1, reason });
    }
    let mut k = 0;
    r.tracks.retain(|_| {
        k += 1;
        !drop_tracks[k - 1]
    });
    r.tracks.extend(parts);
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

fn what_broke(v: &crate::rules::Violation) -> String {
    match v.need > 0.0 {
        true => {
            format!("{} is {:.3} mm from {}, needs {:.3} mm", v.subject, v.gap, v.other, v.need)
        }
        false if v.detail.is_empty() => format!("{} against {}", v.subject, v.other),
        false => format!("{} {}", v.subject, v.detail),
    }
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

#[cfg(test)]
mod tests {
    #[test]
    fn a_dropped_route_with_no_distance_rule_says_what_is_wrong() {
        let v = crate::rules::Violation {
            subject: "tracks[20]".into(),
            other: "planned track".into(),
            detail: "runs on top of planned track on F.Cu for 0.50 mm".into(),
            ..Default::default()
        };
        assert_eq!(
            super::what_broke(&v),
            "tracks[20] runs on top of planned track on F.Cu for 0.50 mm"
        );
        let near = crate::rules::Violation { gap: 0.1, need: 0.2, ..v };
        assert_eq!(
            super::what_broke(&near),
            "tracks[20] is 0.100 mm from planned track, needs 0.200 mm"
        );
    }
}
