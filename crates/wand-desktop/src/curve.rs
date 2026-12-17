/// Points along a short curve from `from` to `to`, including both ends.
pub fn sample_curve(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    const STEPS: i32 = 8;
    let mut points = Vec::with_capacity((STEPS + 1) as usize);
    let dx = f64::from(to.0 - from.0);
    let dy = f64::from(to.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    for step in 0..=STEPS {
        let t = f64::from(step) / f64::from(STEPS);
        let x = f64::from(from.0) + dx * t;
        let y = f64::from(from.1) + dy * t;
        let bend = (t * std::f64::consts::PI).sin() * 12.0;
        points.push((
            (x + (-dy / len) * bend).round() as i32,
            (y + (dx / len) * bend).round() as i32,
        ));
    }
    points
}

/// Straight steps from `from` to `to`, including both ends.
pub fn sample_line(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    const STEPS: i32 = 4;
    let mut points = Vec::with_capacity((STEPS + 1) as usize);
    for step in 0..=STEPS {
        let t = f64::from(step) / f64::from(STEPS);
        let x = f64::from(from.0) + f64::from(to.0 - from.0) * t;
        let y = f64::from(from.1) + f64::from(to.1 - from.1) * t;
        points.push((x.round() as i32, y.round() as i32));
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absolute_human_move_has_intermediate_points() {
        let points = sample_curve((0, 0), (100, 40));
        assert!(points.len() > 2);
        assert_eq!(points.first().copied(), Some((0, 0)));
        assert_eq!(points.last().copied(), Some((100, 40)));
    }
}
