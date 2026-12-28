use crate::negotiate;
use agentee_core::board::Board;
use agentee_core::geom::P;
use agentee_core::layout::{Layout, glob};
use agentee_core::route::{self, RouteOptions, RouteResult};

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

/// Joins the two pads at the ends of a ratsnest line and leaves the rest of the net open.
pub fn join_pads(
    layout: &Layout,
    board: &Board,
    net: usize,
    ends: (P, P),
) -> Result<RouteResult, String> {
    Ok(held(layout, board, negotiate::join_pads(layout, board, net, ends)?))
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
