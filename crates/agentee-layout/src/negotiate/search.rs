use super::grid::Grid;
use super::rules::{NetRule, Place, Rules};
use super::soft::Soft;
use agentee_core::geom::{self, P};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub const DIRS: [(i64, i64); 8] =
    [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
const START: u8 = 8;
const LANDED: u8 = 9;
const VIA_ONLY: u8 = 10;
const WALKED: u8 = 11;
pub const BLOCKED: i8 = i8::MIN;

#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

pub const MAX_WINDOW_CELLS: usize = 2_000_000;

impl Window {
    pub fn around(grid: &Grid, lo: P, hi: P, margin: f64) -> Window {
        let (x0, y0, x1, y1) = grid.span(lo, hi, margin);
        Window { x0, y0, x1: x1.max(x0), y1: y1.max(y0) }.cap()
    }

    pub fn is_whole(&self, grid: &Grid) -> bool {
        self.x0 == 0 && self.y0 == 0 && self.x1 >= grid.w - 1 && self.y1 >= grid.h - 1
    }

    fn cap(mut self) -> Window {
        while self.ww() * self.wh() > MAX_WINDOW_CELLS {
            let wide = self.ww() > self.wh();
            if (wide && self.x0 == self.x1) || (!wide && self.y0 == self.y1) {
                break;
            }
            if wide {
                let cx = (self.x0 + self.x1) / 2;
                self.x0 = (self.x0 + 1).min(cx);
                self.x1 = self.x1.saturating_sub(1).max(self.x0);
            } else {
                let cy = (self.y0 + self.y1) / 2;
                self.y0 = (self.y0 + 1).min(cy);
                self.y1 = self.y1.saturating_sub(1).max(self.y0);
            }
        }
        self
    }

    pub fn fits(&self) -> bool {
        self.ww() * self.wh() <= MAX_WINDOW_CELLS
    }

    pub fn ww(&self) -> usize {
        self.x1 - self.x0 + 1
    }

    pub fn wh(&self) -> usize {
        self.y1 - self.y0 + 1
    }

    pub fn contains(&self, x: usize, y: usize) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}

pub struct Query<'a> {
    pub grid: &'a Grid,
    pub soft: &'a Soft,
    pub rules: &'a Rules,
    pub rule: &'a NetRule,
    pub who: super::grid::Who,
    pub window: Window,
    pub sources: Vec<Source>,
    pub targets: Vec<(usize, u32)>,
    pub entry: Vec<P>,
    pub entry_r: f64,
    pub pres: f32,
    pub hard: bool,
    pub via_cost: f64,
    pub vias: bool,
    pub bend_cost: f64,
    pub zone: &'a [u16],
    pub zone_cost: f64,
    pub reserve: &'a [u16],
    pub reserve_cost: f32,
    pub extra: Option<&'a [i8]>,
    pub outside: f32,
    pub gain: f32,
    pub own: &'a std::collections::HashSet<u32>,
    /// The ways out of and into the pads. The tag of a source or a target is its place here, from 1.
    pub access: &'a [super::shape::Access],
    pub sites: &'a super::shape::Sites,
    pub holes: &'a [(P, super::rules::Hole)],
    pub old: Option<&'a super::soft::Footprint>,
    pub partner: Option<&'a super::pair::Partner>,
    pub entering: Option<&'a [bool]>,
}

/// A cell where a path may start.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub at: usize,
    pub cost: f32,
    pub from: Start,
}

/// What may leave from the start of a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Copper of the net where a track of its full width fits.
    Copper,
    /// Copper of the net where it does not: only a via.
    ViaOnly,
    /// The end of a way out of a pad: its place in `Query::access`, from 1.
    Access(u32),
}

impl Source {
    pub fn tag(&self) -> u32 {
        match self.from {
            Start::Access(tag) => tag,
            Start::Copper | Start::ViaOnly => 0,
        }
    }
}

/// What stacking a via costs on top of it, in vias. It is the last resort: a stack is less
/// reliable than vias side by side.
const STACK_COST: f32 = 2.0;

/// How a `LANDED` or `WALKED` cell was reached from its parent: some steps on the parent's layer,
/// then a via or none.
#[derive(Clone, Copy)]
struct Hop {
    dir: usize,
    steps: usize,
    via: Option<usize>,
}

/// The last via on the way to a cell: its kind, whether it is on another via, and its cell in the
/// window, in 5, 1 and 26 bits.
#[derive(Clone, Copy, PartialEq, Eq)]
struct LastVia(u32);

impl LastVia {
    const NONE: LastVia = LastVia(u32::MAX);

    fn new(kind: usize, stacked: bool, cell: usize) -> LastVia {
        debug_assert!(kind < 32 && cell < (1 << 26) - 1);
        LastVia((cell as u32) << 6 | u32::from(stacked) << 5 | kind as u32)
    }

    fn get(self) -> Option<(usize, bool, usize)> {
        (self != LastVia::NONE).then_some((
            (self.0 & 31) as usize,
            self.0 & 32 != 0,
            (self.0 >> 6) as usize,
        ))
    }
}

#[derive(Clone, Copy)]
struct Slot {
    cost: f32,
    parent: u32,
    stamp: u32,
    dir: u8,
    /// Whether steps to other cells were worked out from here that need its last via to stay.
    left: bool,
    via: LastVia,
}

const FRESH: Slot = Slot {
    cost: f32::INFINITY,
    parent: u32::MAX,
    stamp: 0,
    dir: START,
    left: false,
    via: LastVia::NONE,
};

/// Keeps a way into cell `j` if it is the cheapest so far. The steps from a cell are checked
/// against its last via, so once there are some, only a way in with the same last via replaces it.
fn offer(slots: &mut [Slot], j: usize, new: Slot) -> bool {
    let old = slot(slots, new.stamp, j);
    if new.cost >= old.cost || (old.left && old.via != new.via) {
        return false;
    }
    slots[j] = Slot { left: old.left, ..new };
    true
}
const TARGET: u8 = 1;
const BLOCK: usize = 4;
const MINE: u8 = 2;
const OLD: u8 = 4;
const OLD_VIA: u8 = 8;
const PARTNER: u8 = 128;

#[derive(Default)]
struct Scratch {
    slots: Vec<Slot>,
    flags: Vec<(u32, u8)>,
    heur: Vec<f32>,
    entry: Vec<bool>,
    epoch: u32,
}

impl Scratch {
    fn start(&mut self, n: usize) {
        if self.epoch == u32::MAX {
            self.slots.clear();
            self.flags.clear();
            self.epoch = 0;
        }
        self.epoch += 1;
        if self.slots.len() < n {
            self.slots.resize(n, FRESH);
            self.flags.resize(n, (0, 0));
        }
    }
}

#[inline]
fn slot(v: &[Slot], epoch: u32, k: usize) -> Slot {
    let s = v[k];
    if s.stamp == epoch { s } else { FRESH }
}

#[inline]
fn flag(v: &[(u32, u8)], epoch: u32, k: usize) -> u8 {
    let f = v[k];
    if f.0 == epoch { f.1 } else { 0 }
}

#[inline]
fn set_flag(v: &mut [(u32, u8)], epoch: u32, k: usize, bit: u8) {
    if v[k].0 != epoch {
        v[k] = (epoch, 0);
    }
    v[k].1 |= bit;
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
    static POPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn pops() -> u64 {
    POPS.with(|p| p.get())
}

fn reset<T: Copy>(v: &mut Vec<T>, n: usize, value: T) {
    v.clear();
    v.resize(n, value);
}

pub struct Found {
    pub cells: Vec<(usize, usize, usize)>,
    pub vias: Vec<Option<usize>>,
    pub tag: u32,
    pub end_tag: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct Node {
    f: f32,
    i: u32,
}

impl Eq for Node {}

impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then(o.i.cmp(&self.i))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn bend(d0: u8, d1: usize, cost: f64) -> Option<f64> {
    if d0 >= START {
        return Some(0.0);
    }
    let a = d0 as i64;
    let b = d1 as i64;
    match (a - b).rem_euclid(8).min((b - a).rem_euclid(8)) {
        0 => Some(0.0),
        1 => Some(cost),
        2 => Some(3.0 * cost),
        _ => None,
    }
}

impl Query<'_> {
    #[inline]
    fn lean(&self, j: usize) -> f32 {
        match self.extra.map(|x| x[j]) {
            Some(1) => self.outside,
            Some(-1) => -self.gain,
            _ => 0.0,
        }
    }

    #[inline]
    fn blocked(&self, j: usize) -> bool {
        self.extra.is_some_and(|x| x[j] == BLOCKED)
    }

    pub fn run(&self) -> Option<Found> {
        let grid = self.grid;
        let w = self.window;
        let (ww, wh) = (w.ww(), w.wh());
        let nl = grid.nl;
        let area = ww * wh;
        let n = area * nl;
        let plane = grid.plane();
        let local = |i3: usize| -> Option<usize> {
            let l = i3 / plane;
            let c = i3 % plane;
            let (x, y) = (c % grid.w, c / grid.w);
            w.contains(x, y).then(|| l * area + (y - w.y0) * ww + (x - w.x0))
        };
        SCRATCH.with(|cell| {
            let mut s = cell.borrow_mut();
            self.search(&mut s, local, n, area, ww, wh, plane)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn search(
        &self,
        scratch: &mut Scratch,
        local: impl Fn(usize) -> Option<usize>,
        n: usize,
        area: usize,
        ww: usize,
        wh: usize,
        plane: usize,
    ) -> Option<Found> {
        let grid = self.grid;
        let w = self.window;
        let nl = grid.nl;
        scratch.start(n);
        let epoch = scratch.epoch;
        let Scratch { slots, flags, heur, entry, .. } = scratch;
        let g = grid.g as f32;
        let (bw, bh) = (ww.div_ceil(BLOCK), wh.div_ceil(BLOCK));
        reset(heur, bw * bh, f32::MAX);
        let mut end_tags = std::collections::HashMap::new();
        let mut any_target = false;
        for &(t, tg) in &self.targets {
            if let Some(k) = local(t) {
                set_flag(flags, epoch, k, TARGET);
                let k2 = k % area;
                heur[(k2 / ww / BLOCK) * bw + (k2 % ww) / BLOCK] = 0.0;
                any_target = true;
                if tg != 0 {
                    let cost = |tag: u32| self.access[tag as usize - 1].cost;
                    let kept = end_tags.entry(k).or_insert(tg);
                    if cost(tg) < cost(*kept) {
                        *kept = tg;
                    }
                }
            }
        }
        if !any_target {
            return None;
        }
        // Copper of the net in the cell is an end by itself, whatever else is there.
        if !end_tags.is_empty() {
            for &(t, _) in self.targets.iter().filter(|(_, tg)| *tg == 0) {
                if let Some(k) = local(t) {
                    end_tags.remove(&k);
                }
            }
        }
        if let Some(fp) = self.old {
            let at = |c: u32| {
                let (x, y) = (c as usize % grid.w, c as usize / grid.w);
                w.contains(x, y).then(|| (y - w.y0) * ww + (x - w.x0))
            };
            for l in 0..nl {
                let Some(b) = self.rule.bucket[l] else { continue };
                for k2 in fp.0[b].iter().filter_map(at) {
                    set_flag(flags, epoch, l * area + k2, OLD);
                }
            }
            for (vi, &vb) in self.rule.via_bucket.iter().enumerate().take(4) {
                for k2 in fp.1[vb].iter().filter_map(at) {
                    set_flag(flags, epoch, k2, OLD_VIA << vi);
                }
            }
        }
        if let Some(fp) = self.partner.and_then(|p| p.fp.as_ref()) {
            let at = |c: u32| {
                let (x, y) = (c as usize % grid.w, c as usize / grid.w);
                w.contains(x, y).then(|| (y - w.y0) * ww + (x - w.x0))
            };
            for l in 0..nl {
                let Some(b) = self.rule.bucket[l] else { continue };
                for k2 in fp.0[b].iter().filter_map(at) {
                    set_flag(flags, epoch, l * area + k2, PARTNER);
                }
            }
        }
        let diag = g * std::f32::consts::SQRT_2;
        let (step, step_d) = (g * BLOCK as f32, diag * BLOCK as f32);
        for y in 0..bh {
            for x in 0..bw {
                let i = y * bw + x;
                let mut v = heur[i];
                if x > 0 {
                    v = v.min(heur[i - 1] + step);
                }
                if y > 0 {
                    v = v.min(heur[i - bw] + step);
                    if x > 0 {
                        v = v.min(heur[i - bw - 1] + step_d);
                    }
                    if x + 1 < bw {
                        v = v.min(heur[i - bw + 1] + step_d);
                    }
                }
                heur[i] = v;
            }
        }
        for y in (0..bh).rev() {
            for x in (0..bw).rev() {
                let i = y * bw + x;
                let mut v = heur[i];
                if x + 1 < bw {
                    v = v.min(heur[i + 1] + step);
                }
                if y + 1 < bh {
                    v = v.min(heur[i + bw] + step);
                    if x + 1 < bw {
                        v = v.min(heur[i + bw + 1] + step_d);
                    }
                    if x > 0 {
                        v = v.min(heur[i + bw - 1] + step_d);
                    }
                }
                heur[i] = v;
            }
        }
        let loose = (BLOCK - 1) as f32 * diag;
        let heur = &*heur;
        let h = |k2: usize| (heur[(k2 / ww / BLOCK) * bw + (k2 % ww) / BLOCK] - loose).max(0.0);
        let entry_r2 = self.entry_r * self.entry_r;
        let has_entry = !self.entry.is_empty();
        if has_entry {
            reset(entry, area, false);
        }
        for p in &self.entry {
            let (x0, y0, x1, y1) = grid.span(*p, *p, self.entry_r);
            if x1 == usize::MAX || y1 == usize::MAX {
                continue;
            }
            for y in y0.max(w.y0)..=y1.min(w.y1) {
                for x in x0.max(w.x0)..=x1.min(w.x1) {
                    let c = grid.center(x, y);
                    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                    if dx * dx + dy * dy <= entry_r2 {
                        entry[(y - w.y0) * ww + (x - w.x0)] = true;
                    }
                }
            }
        }
        let entry = &*entry;
        let planar = |l: usize, k2: usize| self.rule.track[l] || (has_entry && entry[k2]);
        let hole = |k: usize| &self.rules.vias[k].hole;
        let via_of = |tag: u32| (tag > 0).then(|| self.access[tag as usize - 1].via).flatten();
        let mut tag = std::collections::HashMap::new();
        let mut heap = BinaryHeap::new();
        let cong = self.rule.congestion();
        let hard = self.hard;
        let rule = self.rule;
        let who = self.who;
        for &c in self.own {
            if let Some(k) = local(c as usize) {
                set_flag(flags, epoch, k, MINE);
            }
        }
        let flags = &*flags;
        let at = |l: usize, x: usize, y: usize| l * area + (y - w.y0) * ww + (x - w.x0);
        let ok = |l: usize, x: usize, y: usize| -> bool {
            let i3 = grid.idx(l, x, y);
            let near_pad = self.entering.is_none_or(|m| m[(y - w.y0) * ww + (x - w.x0)]);
            let need = if near_pad { rule.need[l] } else { rule.band_need[l] };
            if !grid.track_ok(i3, who, need) {
                return false;
            }
            let fl = flag(flags, epoch, at(l, x, y));
            !hard
                || fl & MINE != 0
                || rule.bucket[l].is_none_or(|b| {
                    self.soft.track(b, y * grid.w + x) <= u8::from(fl & PARTNER != 0)
                })
        };
        // A cell keeps one start. Where a neck comes out of a pad both tracks and vias may leave,
        // so a start for vias alone in the same cell is dropped, though it costs less.
        let (last, first): (Vec<&Source>, Vec<&Source>) =
            self.sources.iter().partition(|s| s.from == Start::ViaOnly);
        for s in first.into_iter().chain(last) {
            let Some(k) = local(s.at) else { continue };
            let neck = tag.get(&k).is_some_and(|&t| t > 0 && via_of(t).is_none());
            if s.from == Start::ViaOnly && neck {
                continue;
            }
            let via =
                via_of(s.tag()).map_or(LastVia::NONE, |(_, vk)| LastVia::new(vk, false, k % area));
            let dir = match s.from {
                Start::ViaOnly => VIA_ONLY,
                _ if via != LastVia::NONE => LANDED,
                _ => START,
            };
            if offer(slots, k, Slot { cost: s.cost, stamp: epoch, dir, via, ..FRESH }) {
                tag.insert(k, s.tag());
                heap.push(Node { f: s.cost + h(k % area), i: k as u32 });
            }
        }
        let mut no_via = vec![0u32; if self.holes.is_empty() { 0 } else { area }];
        for &(c, own) in self.holes {
            let widest =
                rule.vias.iter().map(|&vk| self.rules.apart(&own, hole(vk))).fold(0.0, f64::max);
            let reach = widest + grid.g;
            let (x0, y0, x1, y1) = grid.span(c, c, reach);
            if x1 == usize::MAX || y1 == usize::MAX {
                continue;
            }
            for y in y0.max(w.y0)..=y1.min(w.y1) {
                for x in x0.max(w.x0)..=x1.min(w.x1) {
                    let d = geom::dist(self.sites.at(grid, x, y), c);
                    for &vk in &rule.vias {
                        if !self.rules.fits(&own, hole(vk), d) {
                            no_via[(y - w.y0) * ww + (x - w.x0)] |= 1 << vk;
                        }
                    }
                }
            }
        }
        let bend_cost = self.bend_cost;
        let mut hops: std::collections::HashMap<usize, Hop> = std::collections::HashMap::new();
        let open = |l: usize, x: i64, y: i64| {
            if x < 0 || y < 0 || x >= ww as i64 || y >= wh as i64 {
                return false;
            }
            let (x, y) = (x as usize, y as usize);
            let k2 = y * ww + x;
            planar(l, k2) && !self.blocked(l * area + k2) && ok(l, x + w.x0, y + w.y0)
        };
        let track_cost = |l: usize, x: usize, y: usize, d: usize| -> f32 {
            let k2 = y * ww + x;
            let c2 = (y + w.y0) * grid.w + x + w.x0;
            let len = if d % 2 == 1 { diag } else { g };
            let fl = flag(flags, epoch, l * area + k2);
            let count = if fl & MINE != 0 {
                0.0
            } else {
                rule.bucket[l].map(|b| self.soft.track(b, c2) as f32).unwrap_or(0.0)
                    - if fl & OLD != 0 { 1.0 } else { 0.0 }
                    - if fl & PARTNER != 0 { 1.0 } else { 0.0 }
            };
            let hist = self.soft.hist[l * plane + c2];
            let zn = self.zone[l * plane + c2];
            let rn = self.reserve.get(l * plane + c2).copied().unwrap_or(u16::MAX);
            let zone = if zn != u16::MAX && !who.has(zn) { self.zone_cost as f32 } else { 0.0 }
                + if rn != u16::MAX && !who.has(rn) { self.reserve_cost } else { 0.0 };
            len * ((1.0 + zone + self.lean(l * area + k2)).max(0.4)
                + cong * (hist + self.pres * count))
        };
        let lands = |l: usize, x: usize, y: usize| {
            let k2 = y * ww + x;
            let j = l * area + k2;
            let target = flag(flags, epoch, j) & TARGET != 0;
            (planar(l, k2) || target) && !self.blocked(j) && (target || ok(l, x + w.x0, y + w.y0))
        };
        let via_cost = |vi: usize, l: usize, l2: usize, x: usize, y: usize| -> Option<f32> {
            let vk = rule.vias[vi];
            let o = &self.rules.vias[vk];
            let k2 = y * ww + x;
            let c2 = (y + w.y0) * grid.w + x + w.x0;
            if no_via.get(k2).is_some_and(|b| b & (1 << vk) != 0)
                || !grid.via_ok(c2, &o.layers, vk, who, rule.via_need[vi])
            {
                return None;
            }
            let vb = rule.via_bucket[vi];
            let old = vi < 4 && flag(flags, epoch, k2) & (OLD_VIA << vi) != 0;
            let theirs = self.partner.is_some_and(|p| p.has_via(vb, c2));
            let at = self.sites.at(grid, x + w.x0, y + w.y0);
            if let (Some(at), super::grid::Who::Net(net)) =
                (self.sites.pad_at(x + w.x0, y + w.y0), who)
                && !o.layers.iter().all(|&l| {
                    let (need, (d, q)) = (rule.via_need[vi], grid.exact(l, at, net));
                    d * 1e3 > f64::from(need.d) && q * 1e3 > f64::from(need.q)
                })
            {
                return None;
            }
            if self.partner.is_some_and(|p| p.near_via(at, o, self.rules)) {
                return None;
            }
            let count = self.soft.via(vb, c2) as f32
                - if old { 1.0 } else { 0.0 }
                - if theirs { 1.0 } else { 0.0 };
            if hard && count > 0.0 {
                return None;
            }
            let hist = self.soft.hist[l * plane + c2];
            Some(
                (self.via_cost * o.cost) as f32
                    * ((1.0 + self.lean(l2 * area + k2)).max(0.4)
                        + cong * (hist + self.pres * count)),
            )
        };
        let site = |k2: usize| self.sites.at(grid, k2 % ww + w.x0, k2 / ww + w.y0);
        let extra = |p: Place| match p {
            Place::Beside => 0.0,
            Place::On => STACK_COST * self.via_cost as f32,
        };
        // How via `vk` at `k2` may follow the last one.
        let follows = |last: LastVia, vk: usize, k2: usize| -> Option<Place> {
            let Some((from, stacked, at)) = last.get() else { return Some(Place::Beside) };
            let d = if at == k2 { 0.0 } else { geom::dist(site(at), site(k2)) };
            self.rules.follows(from, vk, stacked, d)
        };
        // What the neck or the via at an end adds for a way in with this last via, or `None` where
        // the two vias do not go together. Such a way in is not kept, so it cannot hide one that does.
        let arrives = |last: LastVia, j: usize| -> Option<f32> {
            if flag(flags, epoch, j) & TARGET == 0 {
                return Some(0.0);
            }
            let Some(&tag) = end_tags.get(&j) else { return Some(0.0) };
            let Some((_, vk)) = via_of(tag) else {
                return Some(self.access[tag as usize - 1].cost);
            };
            if last == LastVia::NONE {
                return Some(0.0);
            }
            if last.get().is_some_and(|(from, _, at)| from == vk && at == j % area) {
                return Some(0.0);
            }
            follows(last, vk, j % area).map(extra)
        };
        // One step on a layer in direction `d`.
        let walk = |l: usize, d: usize, (x, y): (usize, usize)| -> Option<((usize, usize), f32)> {
            let (nx, ny) = (x as i64 + DIRS[d].0, y as i64 + DIRS[d].1);
            let square = d % 2 == 0 || (open(l, nx, y as i64) && open(l, x as i64, ny));
            if !square || !open(l, nx, ny) {
                return None;
            }
            let to = (nx as usize, ny as usize);
            Some((to, track_cost(l, to.0, to.1, d)))
        };
        let ends: Vec<(usize, usize)> =
            end_tags.iter().filter_map(|(&k, &tag)| via_of(tag).map(|(_, vk)| (k, vk))).collect();
        let near =
            |a: usize, b: usize| (self.rules.apart(hole(a), hole(b)) / grid.g).ceil() as usize + 2;
        // The rules find any two holes through a shared dielectric that are too close, but not two
        // that only meet on a layer. A via in a pad may be of any type, not only of the class.
        let may_meet = rule.vias.iter().any(|&a| rule.vias.iter().any(|&b| self.rules.meet(a, b)));
        let mut hit = None;
        let mut popped = 0u64;
        while let Some(Node { f, i }) = heap.pop() {
            popped += 1;
            let k = i as usize;
            let me = slot(slots, epoch, k);
            let here = me.cost;
            if f > here + h(k % area) + 1e-4 {
                continue;
            }
            let l = k / area;
            let k2 = k % area;
            let (lx, ly) = (k2 % ww, k2 / ww);
            let d0 = me.dir;
            if flag(flags, epoch, k) & TARGET != 0 {
                hit = Some(k);
                break;
            }
            slots[k].left = may_meet;
            let step = |cost: f32, dir: u8, via: LastVia| Slot {
                cost,
                parent: k as u32,
                stamp: epoch,
                dir,
                left: false,
                via,
            };
            let walks = planar(l, k2) && d0 != VIA_ONLY;
            if walks {
                let free = DIRS.map(|(dx, dy)| open(l, lx as i64 + dx, ly as i64 + dy));
                for (d, (dx, dy)) in DIRS.iter().enumerate() {
                    if !free[d] {
                        continue;
                    }
                    if d % 2 == 1 && !(free[d - 1] && free[(d + 1) % 8]) {
                        continue;
                    }
                    let Some(turn) = bend(d0, d, bend_cost) else { continue };
                    let (nx, ny) = ((lx as i64 + dx) as usize, (ly as i64 + dy) as usize);
                    let j2 = ny * ww + nx;
                    let j = l * area + j2;
                    let Some(end) = arrives(me.via, j) else { continue };
                    let c = here + track_cost(l, nx, ny, d) + turn as f32 + end;
                    if offer(slots, j, step(c, d as u8, me.via)) {
                        heap.push(Node { f: c + h(j2), i: j as u32 });
                    }
                }
            }
            // A cell keeps only its cheapest way in. Next to a via that is one more via right
            // there, from which the next via or the one at an end is too close. So the steps
            // away from a via are one move with what comes after them.
            if let Some((from, ..)) = me.via.get().filter(|_| walks) {
                for &(j, vk) in ends.iter().filter(|(j, _)| j / area == l) {
                    let (ex, ey) = (j % area % ww, j % area / ww);
                    let (dx, dy) = (ex as i64 - lx as i64, ey as i64 - ly as i64);
                    let n = dx.abs().max(dy.abs()) as usize;
                    let straight = dx == 0 || dy == 0 || dx.abs() == dy.abs();
                    if n == 0 || !straight || n > near(from, vk) {
                        continue;
                    }
                    let Some(end) = arrives(me.via, j) else { continue };
                    let Some(d) = DIRS.iter().position(|&s| s == (dx.signum(), dy.signum())) else {
                        continue;
                    };
                    let mut at = ((lx, ly), here + end);
                    let there = (0..n).all(|_| {
                        walk(l, d, at.0).is_some_and(|(to, c)| {
                            at = (to, at.1 + c);
                            true
                        })
                    });
                    if there && offer(slots, j, step(at.1, WALKED, me.via)) {
                        hops.insert(j, Hop { dir: d, steps: n, via: None });
                        heap.push(Node { f: at.1 + h(j % area), i: j as u32 });
                    }
                }
                for (vi, &vk) in rule.vias.iter().enumerate().take(rule.class_vias) {
                    if !self.vias
                        || !self.rules.vias[vk].layers.contains(&l)
                        || !self.rules.meet(from, vk)
                        || follows(me.via, vk, k2) == Some(Place::Beside)
                    {
                        continue;
                    }
                    for d in 0..DIRS.len() {
                        let mut at = ((lx, ly), here);
                        for n in 1..=near(from, vk) {
                            let Some((to, c)) = walk(l, d, at.0) else { break };
                            at = (to, at.1 + c);
                            let to2 = to.1 * ww + to.0;
                            if follows(me.via, vk, to2) != Some(Place::Beside) {
                                continue;
                            }
                            let mut fits = false;
                            for &l2 in self.rules.vias[vk].layers.iter().filter(|&&l2| l2 != l) {
                                let j = l2 * area + to2;
                                let via = LastVia::new(vk, false, to2);
                                if !lands(l2, to.0, to.1) {
                                    continue;
                                }
                                let Some(end) = arrives(via, j) else { continue };
                                let Some(c) = via_cost(vi, l, l2, to.0, to.1) else { continue };
                                fits = true;
                                let cost = at.1 + c + end;
                                if offer(slots, j, step(cost, LANDED, via)) {
                                    hops.insert(j, Hop { dir: d, steps: n, via: Some(vk) });
                                    heap.push(Node { f: cost + h(to2), i: j as u32 });
                                }
                            }
                            if fits {
                                break;
                            }
                        }
                    }
                }
            }
            if !self.vias {
                continue;
            }
            for l2 in 0..nl {
                if l2 == l || !lands(l2, lx, ly) {
                    continue;
                }
                let j = l2 * area + k2;
                let mut best: Option<(f32, usize, LastVia)> = None;
                for (vi, &vk) in rule.vias.iter().enumerate().take(rule.class_vias) {
                    if !self.rules.vias[vk].joins(l, l2) {
                        continue;
                    }
                    let Some(place) = follows(me.via, vk, k2) else { continue };
                    let via = LastVia::new(vk, place == Place::On, k2);
                    let Some(end) = arrives(via, j) else { continue };
                    let Some(c) = via_cost(vi, l, l2, lx, ly) else { continue };
                    let c = c + extra(place) + end;
                    if best.is_none_or(|b| c < b.0) {
                        best = Some((c, vk, via));
                    }
                }
                let Some((c, vk, via)) = best else { continue };
                let c = here + c;
                if offer(slots, j, step(c, LANDED, via)) {
                    hops.insert(j, Hop { dir: 0, steps: 0, via: Some(vk) });
                    heap.push(Node { f: c + h(k2), i: j as u32 });
                }
            }
        }
        POPS.with(|p| p.set(p.get() + popped));
        let end = hit?;
        let mut cells = Vec::new();
        let mut vias = Vec::new();
        let mut c = end;
        loop {
            let k2 = c % area;
            let (mut x, mut y) = (k2 % ww + w.x0, k2 / ww + w.y0);
            let sc = slot(slots, epoch, c);
            let hop = (matches!(sc.dir, LANDED | WALKED) && sc.parent != u32::MAX)
                .then(|| hops.get(&c).copied())
                .flatten();
            match hop {
                None => {
                    cells.push((c / area, x, y));
                    vias.push(None);
                }
                Some(hop) => {
                    if hop.via.is_some() {
                        cells.push((c / area, x, y));
                        vias.push(hop.via);
                    }
                    for _ in 0..hop.steps {
                        cells.push((sc.parent as usize / area, x, y));
                        vias.push(None);
                        x = (x as i64 - DIRS[hop.dir].0) as usize;
                        y = (y as i64 - DIRS[hop.dir].1) as usize;
                    }
                }
            }
            if sc.parent == u32::MAX {
                break;
            }
            c = sc.parent as usize;
        }
        cells.reverse();
        vias.reverse();
        Some(Found {
            cells,
            vias,
            tag: tag.get(&c).copied().unwrap_or(0),
            end_tag: end_tags.get(&end).copied().unwrap_or(0),
        })
    }
}

pub fn seg_cells(grid: &Grid, p: P, q: P) -> Vec<(usize, usize)> {
    let n = (geom::dist(p, q) / (grid.g * 0.25)).ceil().max(1.0) as usize;
    let mut out: Vec<(usize, usize)> = Vec::new();
    for k in 0..=n {
        let t = k as f64 / n as f64;
        let at = [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
        let (x, y) = grid.cell(at);
        if grid.inside(x, y) {
            let c = (x as usize, y as usize);
            if out.last() != Some(&c) {
                out.push(c);
            }
        }
    }
    out
}
