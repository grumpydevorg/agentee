use crate::negotiate;
use agentee_core::board::Board;
use agentee_core::layout::{Layout, glob};
use agentee_core::route::{self, RouteOptions, RouteResult};

/// How often `route` goes on after the first go.
const MORE_GOES: usize = 4;
/// With more connections than this left over the board is too full, and going on only takes time.
const MOST_LEFT: usize = 8;

pub fn needs_grid_router(opts: &RouteOptions) -> bool {
    opts.connection.is_some()
        || !opts.corridors.is_empty()
        || !opts.fences.is_empty()
        || !opts.tiers.is_empty()
        || !opts.class_order.is_empty()
}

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

fn negotiated(
    layout: &Layout,
    board: &Board,
    opts: &RouteOptions,
    nets: Vec<String>,
) -> Result<RouteResult, String> {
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
    let base = negotiate::Base::new(layout, board, &n)?;
    let mut guide = negotiate::Guide::default();
    let mut best: Option<RouteResult> = None;
    for _ in 0..=MORE_GOES {
        let out = negotiate::route_on(layout, &base, &n, &guide);
        let r = route::hold_to_rules(layout, board, out.result);
        let r = route::drop_spare_vias(layout, board, r);
        if best.as_ref().is_none_or(|b| r.routed > b.routed) {
            best = Some(r);
        }
        if out.winnable == 0 || out.winnable > MOST_LEFT {
            break;
        }
        // The nets that are done keep their tracks until one that is left over needs the room, and
        // the crowded places stay as dear as they had become.
        guide =
            negotiate::Guide { hist: Some(out.hist), warm: Some(out.warm), ..Default::default() };
    }
    Ok(best.unwrap_or_default())
}

pub fn route(layout: &Layout, board: &Board, opts: &RouteOptions) -> Result<RouteResult, String> {
    if needs_grid_router(opts) {
        return route::route(layout, board, opts);
    }
    let wanted = targets(layout, &opts.nets);
    if wanted.is_empty() {
        return Err("no net matches".into());
    }
    negotiated(layout, board, opts, wanted)
}
