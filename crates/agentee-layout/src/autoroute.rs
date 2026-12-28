use crate::negotiate;
use agentee_core::board::Board;
use agentee_core::geom::P;
use agentee_core::layout::{Layout, Track, TrackSource, Via, glob};
use agentee_core::neck::{NeckOptions, neck};
use agentee_core::route::{self, RouteOptions, RouteResult, RoutedTrack};

fn targets(layout: &Layout, nets: &[String]) -> Vec<String> {
    let planes = agentee_core::tie::plane_nets(layout);
    (0..layout.nets.len())
        .filter(|&n| {
            let name = &layout.nets[n].name;
            nets.iter().any(|g| g == name)
                || (!planes.contains(&n) && nets.iter().any(|g| glob(g, name)))
        })
        .map(|n| layout.nets[n].name.clone())
        .collect()
}

fn held(layout: &Layout, board: &Board, r: RouteResult) -> RouteResult {
    route::drop_spare_vias(layout, board, route::hold_to_rules(layout, board, r))
}

/// Narrows the new tracks of `net` where they enter a pad that is too small for them.
fn necked(
    layout: &Layout,
    board: &Board,
    net: usize,
    mut r: RouteResult,
) -> Result<RouteResult, String> {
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

/// Joins the two pads at the ends of a ratsnest line and leaves the rest of the net open.
pub fn join_pads(
    layout: &Layout,
    board: &Board,
    net: usize,
    ends: (P, P),
) -> Result<RouteResult, String> {
    necked(layout, board, net, held(layout, board, negotiate::join_pads(layout, board, net, ends)?))
}

pub fn route(layout: &Layout, board: &Board, opts: &RouteOptions) -> Result<RouteResult, String> {
    let nets = targets(layout, &opts.nets);
    if nets.is_empty() {
        return Err("no net matches".into());
    }
    let n = negotiate::Options {
        nets,
        layers: opts.layers.clone(),
        via: opts.via.clone(),
        grid: opts.grid,
        via_cost: opts.via_cost,
        bend_cost: opts.bend_cost,
        via_in_pad: opts.via_in_pad,
        ..Default::default()
    };
    Ok(held(layout, board, negotiate::route(layout, board, &n)?))
}
