//! Path optimisation of K40 Whisperer: port of `Sort_Paths`,
//! `point_inside_polygon`, `optimize_paths`, `remove_self_references` and
//! `addlist` in `k40_whisperer.py`.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::egv::ECoord;

/// Finds loop start and end indexes and orders the loops by the distance
/// between the end of one loop and the nearest start or end of another.
///
/// Port of `Sort_Paths`: returns `(start, end)` index pairs. `end` can be
/// lower than `start`: the loop is then travelled backwards.
pub fn sort_paths(ecoords: &[ECoord]) -> Vec<(usize, usize)> {
    let mut lbeg: Vec<usize> = Vec::new();
    let mut lend: Vec<usize> = Vec::new();
    if let Some(first) = ecoords.first() {
        lbeg.push(0);
        let mut loop_old = first.loop_id;
        let mut last = 0usize;
        for (i, e) in ecoords.iter().enumerate().skip(1) {
            last = i;
            if e.loop_id != loop_old {
                lbeg.push(i);
                lend.push(i - 1);
            }
            loop_old = e.loop_id;
        }
        lend.push(last);
    }

    let mut order_out: Vec<(usize, usize)> = Vec::new();
    if lbeg.is_empty() {
        return order_out;
    }
    order_out.push((lbeg[0], lend[0]));
    let mut use_beg = 0u8;
    let mut inext = 0usize;
    let total = lbeg.len();
    for _ in 0..total - 1 {
        let ii = if use_beg == 1 {
            let v = lbeg.remove(inext);
            lend.remove(inext);
            v
        } else {
            let v = lend.remove(inext);
            lbeg.remove(inext);
            v
        };
        let xcur = ecoords[ii].x;
        let ycur = ecoords[ii].y;

        let dx = xcur - ecoords[lbeg[0]].x;
        let dy = ycur - ecoords[lbeg[0]].y;
        let mut min_dist = dx * dx + dy * dy;

        let dxe = xcur - ecoords[lend[0]].x;
        let dye = ycur - ecoords[lend[0]].y;
        let mut min_diste = dxe * dxe + dye * dye;

        inext = 0;
        let mut inexte = 0usize;
        for j in 1..lbeg.len() {
            let dx = xcur - ecoords[lbeg[j]].x;
            let dy = ycur - ecoords[lbeg[j]].y;
            let dist = dx * dx + dy * dy;
            if dist < min_dist {
                min_dist = dist;
                inext = j;
            }
            let dxe = xcur - ecoords[lend[j]].x;
            let dye = ycur - ecoords[lend[j]].y;
            let diste = dxe * dxe + dye * dye;
            if diste < min_diste {
                min_diste = diste;
                inexte = j;
            }
        }
        if min_diste < min_dist {
            inext = inexte;
            order_out.push((lend[inexte], lbeg[inexte]));
            use_beg = 1;
        } else {
            order_out.push((lbeg[inext], lend[inext]));
            use_beg = 0;
        }
    }
    order_out
}

/// Returns `1` when the point is inside the polygon, `-1` otherwise
/// (port of `point_inside_polygon`; the original starts at `-1`).
pub fn point_inside_polygon(x: f64, y: f64, poly: &[(f64, f64)]) -> i32 {
    let n = poly.len();
    if n == 0 {
        return -1;
    }
    let mut inside = -1i32;
    let (mut p1x, mut p1y) = poly[0];
    for i in 0..=n {
        let (p2x, p2y) = poly[i % n];
        if y > p1y.min(p2y) && y <= p1y.max(p2y) && x <= p1x.max(p2x) && p1y != p2y {
            let xinters = (y - p1y) * (p2x - p1x) / (p2y - p1y) + p1x;
            if p1x == p2x || x <= xinters {
                inside = -inside;
            }
        }
        p1x = p2x;
        p1y = p2y;
    }
    inside
}

/// Port of `remove_self_references`. `owner` is the index of the list in
/// `loop_tree` that plays the role of the `loops` argument of the original.
fn remove_self_references(
    loop_numbers: &mut Vec<usize>,
    owner: usize,
    loop_tree: &mut [Vec<usize>],
    depth: usize,
) {
    if depth > 500 {
        return;
    }
    let n = loop_tree[owner].len();
    for i in 0..n {
        if i >= loop_tree[owner].len() {
            break;
        }
        let value = loop_tree[owner][i];
        for j in 0..loop_numbers.len() {
            if value == loop_numbers[j] {
                loop_tree[owner].remove(i);
                return;
            }
        }
        if !loop_tree[value].is_empty() {
            loop_numbers.push(value);
            remove_self_references(loop_numbers, value, loop_tree, depth + 1);
        }
    }
}

/// Port of `addlist`: adds the loops of `list` and the loops inside them to
/// `order` (children before parents).
fn add_list(
    list: &[usize],
    loop_tree: &mut [Vec<usize>],
    loops: &mut [Option<usize>],
    order: &mut Vec<usize>,
    depth: usize,
) {
    for &i in list {
        if !loop_tree[i].is_empty() && depth < 500 {
            let sub = loop_tree[i].clone();
            add_list(&sub, loop_tree, loops, order, depth + 1);
            loop_tree[i].clear();
        }
        if let Some(value) = loops[i].take() {
            order.push(value);
        }
    }
}

/// Port of `optimize_paths`: reorders and joins the ecoords to reduce travel
/// moves. With `inside_check`, inner loops are cut before the loops that
/// contain them.
pub fn optimize_paths(ecoords: &[ECoord], inside_check: bool) -> Vec<ECoord> {
    let order_out = sort_paths(ecoords);
    let mut lastx = -999.0_f64;
    let mut lasty = -999.0_f64;
    let acc = 0.004_f64;
    let mut cuts: Vec<Vec<(f64, f64)>> = Vec::new();

    for (a, b) in order_out {
        let step: i64 = if a > b { -1 } else { 1 };
        let mut loop_old = -1_i32;
        let mut i = a as i64;
        let end = b as i64 + step;
        while i != end {
            let idx = i as usize;
            let x1 = ecoords[idx].x;
            let y1 = ecoords[idx].y;
            let loop_id = ecoords[idx].loop_id;
            if loop_id != loop_old {
                let dx = x1 - lastx;
                let dy = y1 - lasty;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > acc {
                    cuts.push(vec![(x1, y1)]);
                } else if let Some(last) = cuts.last_mut() {
                    last.push((x1, y1));
                }
            } else if let Some(last) = cuts.last_mut() {
                last.push((x1, y1));
            }
            lastx = x1;
            lasty = y1;
            loop_old = loop_id;
            i += step;
        }
    }

    let mut out = Vec::new();
    if inside_check {
        let nloops = cuts.len();
        let mut loop_tree: Vec<Vec<usize>> = vec![Vec::new(); nloops];
        for iloop in 0..nloops {
            let ipoly = &cuts[iloop];
            if ipoly.is_empty() {
                continue;
            }
            for jloop in 0..nloops {
                if jloop == iloop {
                    continue;
                }
                let (x, y) = cuts[jloop][0];
                if point_inside_polygon(x, y, ipoly) > 0 {
                    loop_tree[iloop].push(jloop);
                }
            }
        }
        for i in 0..nloops {
            let mut lns = vec![i];
            remove_self_references(&mut lns, i, &mut loop_tree, 0);
        }

        let mut order: Vec<usize> = Vec::new();
        let mut loops: Vec<Option<usize>> = (0..nloops).map(Some).collect();
        for i in 0..nloops {
            if !loop_tree[i].is_empty() {
                let children = loop_tree[i].clone();
                add_list(&children, &mut loop_tree, &mut loops, &mut order, 0);
                loop_tree[i].clear();
            }
            if let Some(value) = loops[i].take() {
                order.push(value);
            }
        }
        for i in order {
            for &(x, y) in &cuts[i] {
                out.push(ECoord::new(x, y, i as i32));
            }
        }
    } else {
        for (i, line) in cuts.iter().enumerate() {
            for &(x, y) in line {
                out.push(ECoord::new(x, y, i as i32));
            }
        }
    }
    out
}
