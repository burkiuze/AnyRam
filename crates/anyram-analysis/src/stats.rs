//! Small robust statistics helpers.

/// Median of a slice (copied and sorted). `None` for empty input or NaN.
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() || values.iter().any(|v| v.is_nan()) {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

/// Median absolute deviation around the median.
pub fn mad(values: &[f64]) -> Option<f64> {
    let m = median(values)?;
    let dev: Vec<f64> = values.iter().map(|v| (v - m).abs()).collect();
    median(&dev)
}

/// Theil–Sen slope estimator: the median of all pairwise slopes. Robust to
/// up to ~29 % outliers. Input is downsampled to at most `MAX_POINTS`
/// bucket medians first so the O(n²) step stays cheap.
pub fn theil_sen(points: &[(f64, f64)]) -> Option<f64> {
    const MAX_POINTS: usize = 200;
    let pts = if points.len() > MAX_POINTS {
        bucket_median(points, MAX_POINTS)
    } else {
        points.to_vec()
    };
    if pts.len() < 2 {
        return None;
    }
    let mut slopes = Vec::with_capacity(pts.len() * (pts.len() - 1) / 2);
    for i in 0..pts.len() {
        for j in i + 1..pts.len() {
            let dx = pts[j].0 - pts[i].0;
            if dx.abs() > f64::EPSILON {
                slopes.push((pts[j].1 - pts[i].1) / dx);
            }
        }
    }
    median(&slopes)
}

/// Intercept matching a given slope: `median(y - slope * x)`.
pub fn intercept(points: &[(f64, f64)], slope: f64) -> Option<f64> {
    let r: Vec<f64> = points.iter().map(|(x, y)| y - slope * x).collect();
    median(&r)
}

/// Split points into `buckets` equal-width x ranges and keep the median of
/// each non-empty bucket (x = median x, y = median y).
pub fn bucket_median(points: &[(f64, f64)], buckets: usize) -> Vec<(f64, f64)> {
    bucket_by(points, buckets, median)
}

/// Like [`bucket_median`] but keeps each bucket's minimum y. The rolling
/// floor of a series is robust against garbage-collection sawtooth spikes.
pub fn bucket_min(points: &[(f64, f64)], buckets: usize) -> Vec<(f64, f64)> {
    bucket_by(points, buckets, |ys| ys.iter().copied().reduce(f64::min))
}

fn bucket_by(
    points: &[(f64, f64)],
    buckets: usize,
    f: impl Fn(&[f64]) -> Option<f64>,
) -> Vec<(f64, f64)> {
    if points.is_empty() || buckets == 0 {
        return Vec::new();
    }
    let x0 = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let x1 = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let width = (x1 - x0) / buckets as f64;
    if width <= 0.0 {
        let ys: Vec<f64> = points.iter().map(|p| p.1).collect();
        return f(&ys).map(|y| vec![(x0, y)]).unwrap_or_default();
    }
    let mut xs: Vec<Vec<f64>> = vec![Vec::new(); buckets];
    let mut ys: Vec<Vec<f64>> = vec![Vec::new(); buckets];
    for (x, y) in points {
        let idx = (((x - x0) / width) as usize).min(buckets - 1);
        xs[idx].push(*x);
        ys[idx].push(*y);
    }
    xs.iter()
        .zip(ys.iter())
        .filter(|(x, _)| !x.is_empty())
        .filter_map(|(x, y)| Some((median(x)?, f(y)?)))
        .collect()
}

/// Largest drop from a running peak, in y units.
pub fn max_drawdown(ys: &[f64]) -> f64 {
    let mut peak = f64::NEG_INFINITY;
    let mut dd: f64 = 0.0;
    for &y in ys {
        peak = peak.max(y);
        dd = dd.max(peak - y);
    }
    dd
}

/// Largest-triangle-three-buckets style downsampling for charts: keeps the
/// first and last points and, per bucket, the min and max y so spikes stay
/// visible. Returns at most `max_points` points (≥ 4).
pub fn downsample_minmax(points: &[(f64, f64)], max_points: usize) -> Vec<(f64, f64)> {
    let max_points = max_points.max(4);
    if points.len() <= max_points {
        return points.to_vec();
    }
    let buckets = (max_points - 2) / 2;
    let inner = &points[1..points.len() - 1];
    let per = inner.len().div_ceil(buckets);
    let mut out = Vec::with_capacity(max_points);
    out.push(points[0]);
    for chunk in inner.chunks(per.max(1)) {
        let (mut lo, mut hi) = (chunk[0], chunk[0]);
        for p in chunk {
            if p.1 < lo.1 {
                lo = *p;
            }
            if p.1 > hi.1 {
                hi = *p;
            }
        }
        if lo.0 <= hi.0 {
            out.push(lo);
            if hi != lo {
                out.push(hi);
            }
        } else {
            out.push(hi);
            out.push(lo);
        }
    }
    out.push(points[points.len() - 1]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_and_mad() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(median(&[1.0, f64::NAN]), None);
        assert_eq!(mad(&[1.0, 1.0, 2.0, 2.0, 4.0, 6.0, 9.0]), Some(1.0));
    }

    #[test]
    fn theil_sen_exact_line_and_outliers() {
        let pts: Vec<(f64, f64)> = (0..50).map(|i| (i as f64, 3.0 * i as f64 + 7.0)).collect();
        assert!((theil_sen(&pts).unwrap() - 3.0).abs() < 1e-9);
        let mut noisy = pts.clone();
        for i in (0..50).step_by(7) {
            noisy[i].1 += 1000.0; // 15 % outliers
        }
        assert!((theil_sen(&noisy).unwrap() - 3.0).abs() < 0.2);
        assert!((intercept(&pts, 3.0).unwrap() - 7.0).abs() < 1e-9);
        assert_eq!(theil_sen(&[(1.0, 1.0)]), None);
    }

    #[test]
    fn theil_sen_downsamples_large_input() {
        let pts: Vec<(f64, f64)> = (0..5000).map(|i| (i as f64, -0.5 * i as f64)).collect();
        assert!((theil_sen(&pts).unwrap() + 0.5).abs() < 1e-6);
    }

    #[test]
    fn buckets_and_drawdown() {
        let pts: Vec<(f64, f64)> = (0..100).map(|i| (i as f64, (i % 10) as f64)).collect();
        let mins = bucket_min(&pts, 10);
        assert_eq!(mins.len(), 10);
        assert!(mins.iter().all(|p| p.1 == 0.0));
        assert_eq!(max_drawdown(&[1.0, 5.0, 2.0, 6.0, 5.5]), 3.0);
        assert_eq!(max_drawdown(&[1.0, 2.0, 3.0]), 0.0);
        assert_eq!(
            bucket_median(&[(1.0, 2.0), (1.0, 4.0)], 3),
            vec![(1.0, 3.0)]
        );
    }

    #[test]
    fn downsample_keeps_extremes_and_bounds() {
        let mut pts: Vec<(f64, f64)> = (0..10_000).map(|i| (i as f64, 1.0)).collect();
        pts[5000].1 = 99.0;
        let d = downsample_minmax(&pts, 300);
        assert!(d.len() <= 300);
        assert!(d.iter().any(|p| p.1 == 99.0), "spike must survive");
        assert_eq!(d.first(), pts.first());
        assert_eq!(d.last(), pts.last());
        assert!(d.windows(2).all(|w| w[0].0 <= w[1].0), "x must stay sorted");
    }
}
