use crate::negotiate::{self, RouteResult};
use agentee_core::board::Board;
use agentee_core::geom::P;
use agentee_core::layout::{Layout, Track, TrackSource, Via};
use agentee_core::neck::{NeckOptions, neck};
use agentee_core::route::{self, Drawn, RouteOptions, RoutedTrack};

fn held(layout: &Layout, board: &Board, r: Drawn) -> Drawn {
    route::drop_spare_vias(layout, board, route::hold_to_rules(layout, board, r))
}

/// Narrows the new tracks of `net` where they enter a pad that is too small for them.
fn necked(layout: &Layout, board: &Board, net: usize, mut r: Drawn) -> Result<Drawn, String> {
    let name = &layout.nets[net].name;
    let mut with = layout.clone();
    let first = with.tracks.len();
    with.tracks.extend(r.tracks.iter().map(|t| Track {
        source: TrackSource::Generated,
        net,
        layer: t.layer.clone(),
        width: t.width.unwrap_or(layout.nets[net].width),
        points: t.points.clone(),
    }));
    with.vias.extend(r.vias.iter().filter_map(|v| {
        let spec = board.vias.iter().find(|s| s.name == v.via)?;
        Some(Via::of(spec, net, v.at, &layout.copper))
    }));
    let opts = NeckOptions { nets: vec![name.clone()], ..Default::default() };
    for e in neck(&with, board, &opts)?.edits {
        let Some(t) = e.track.checked_sub(first).and_then(|k| r.tracks.get_mut(k)) else {
            continue;
        };
        t.points = e.points;
        let layer = t.layer.clone();
        r.tracks.extend(e.necks.into_iter().map(|n| RoutedTrack {
            net: name.clone(),
            layer: layer.clone(),
            width: Some(n.width),
            points: n.points,
        }));
    }
    Ok(r)
}

/// How often `route` goes on after the first go.
const MORE_GOES: usize = 4;
/// With more connections than this left over the board is too full, and going on only takes time.
const MOST_LEFT: usize = 8;

/// Joins the two pads at the ends of a ratsnest line and leaves the rest of the net open.
pub fn join_pads(
    layout: &Layout,
    board: &Board,
    net: usize,
    ends: (P, P),
) -> Result<RouteResult, String> {
    let opts = negotiate::Options::default();
    let base = negotiate::Base::between(layout, board, &opts, net, ends)?;
    let out = negotiate::route_on(layout, &base, &opts, &Default::default());
    let drawn = necked(layout, board, net, held(layout, board, out.drawn))?;
    Ok(base.measure(layout, board, drawn))
}

pub fn route(layout: &Layout, board: &Board, opts: &RouteOptions) -> Result<RouteResult, String> {
    if opts.nets.is_empty() {
        return Err("no net matches".into());
    }
    let n = negotiate::Options {
        nets: opts.nets.clone(),
        layers: opts.layers.clone(),
        via: opts.via.clone(),
        grid: opts.grid,
        via_cost: opts.via_cost,
        bend_cost: opts.bend_cost,
        via_in_pad: opts.via_in_pad,
        ..Default::default()
    };
    let base = negotiate::Base::new(layout, board, &n)?;
    let mut guide = negotiate::Guide::default();
    let go = |guide: &negotiate::Guide| {
        let mut out = negotiate::route_on(layout, &base, &n, guide);
        let drawn = held(layout, board, std::mem::take(&mut out.drawn));
        (base.measure(layout, board, drawn), out)
    };
    let (mut best, mut out) = go(&guide);
    for _ in 0..MORE_GOES {
        if out.winnable == 0 || out.winnable > MOST_LEFT {
            break;
        }
        // The nets that are done keep their tracks until one that is left over needs the room, and
        // the crowded places stay as dear as they had become.
        guide =
            negotiate::Guide { hist: Some(out.hist), warm: Some(out.warm), ..Default::default() };
        let r;
        (r, out) = go(&guide);
        if r.routed > best.routed {
            best = r;
        }
    }
    Ok(best)
}
