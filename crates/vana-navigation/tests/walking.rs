use glam::Vec3;
use std::time::Duration;
use vana_navigation::{Goal, Progress, Search, Terrain};

#[test]
fn short_walk_can_find_a_narrow_landing_between_grid_columns() {
    struct Landing;
    impl Terrain for Landing {
        fn height(&self, p: Vec3, _: f32) -> Option<f32> {
            (p.x.abs() < 6. && p.z.abs() < 15. && (!(2.0..=9.0).contains(&p.z) || (p.x - 1.5).abs() < 0.4))
                .then_some(0.)
        }
        fn traverse(&self, a: Vec3, b: Vec3) -> Option<Vec3> {
            (0..=10).all(|i| self.height(a.lerp(b, i as f32 / 10.), 0.).is_some()).then_some(b)
        }
    }
    let goal = Goal { centre: Vec3::new(0., 0., 12.), tolerance: 0.25 };
    let mut search = Search::new(Vec3::ZERO, vec![goal]);
    loop {
        if let Progress::Finished(path) = search.advance(&Landing, Duration::from_millis(5)) {
            let path = path.expect("walk across the narrow landing");
            assert!(path.windows(2).all(|p| Landing.traverse(p[0], p[1]).is_some()));
            break;
        }
    }
}

#[test]
fn can_cross_stairs_where_the_ramp_is_not_a_valid_stopping_point() {
    struct Ramp;
    impl Terrain for Ramp {
        fn height(&self, p: Vec3, _: f32) -> Option<f32> {
            (p.x.abs() < 0.5 && p.z >= 0. && p.z <= 16.).then_some(((p.z - 6.) / 4.).clamp(0., 1.))
        }
        fn traverse(&self, a: Vec3, b: Vec3) -> Option<Vec3> {
            ((b.z <= 6. || b.z >= 10.) && a.distance(b) < 8.).then_some(b)
        }
    }
    let goal = Goal { centre: Vec3::new(0., 1., 15.), tolerance: 0.25 };
    let mut search = Search::new(Vec3::ZERO, vec![goal]);
    loop {
        if let Progress::Finished(path) = search.advance(&Ramp, Duration::from_millis(5)) {
            let path = path.expect("sweep to the far landing");
            assert!(path.windows(2).all(|p| Ramp.traverse(p[0], p[1]).is_some()));
            break;
        }
    }
}

// A small room with a wall between two grid columns. Only a swept segment can see it.
struct Room {
    opening: bool,
}

#[test]
fn rejoining_pays_for_the_last_edge_and_uses_the_nearer_opening() {
    let room = Room { opening: true };
    let goal = |x, z| Goal { centre: Vec3::new(x, 0., z), tolerance: 0.25 };
    for (start, goals, expected) in [
        (Vec3::ZERO, vec![goal(3., 0.), goal(1., 0.)], Vec3::X),
        // The closest point as the crow flies is across the wall. Joining at
        // its northern end is cheaper than going around it and doubling back.
        (Vec3::new(4., 0., 0.), vec![goal(6., 0.), goal(6., 4.), goal(6., -5.)], Vec3::new(6., 0., 4.)),
    ] {
        let mut search = Search::rejoin(start, goals);
        assert!(matches!(search.advance(&room, Duration::ZERO), Progress::Searching));
        let Progress::Finished(Some(path)) = search.advance(&room, Duration::from_secs(1)) else {
            panic!("missing rejoin")
        };
        assert_eq!(path.last(), Some(&expected));
        assert!(path.windows(2).all(|step| room.traverse(step[0], step[1]).is_some()));
    }
}

#[test]
fn an_open_staircase_becomes_one_heading_without_skipping_collision() {
    let room = Room { opening: true };
    let steps = [
        Vec3::new(0., 0., 3.),
        Vec3::new(2., 0., 3.),
        Vec3::new(4., 0., 4.),
        Vec3::new(6., 0., 4.),
        Vec3::new(8., 0., 5.),
        Vec3::new(10., 0., 5.),
        Vec3::new(12., 0., 6.),
    ];
    let checked = vana_navigation::validate(&room, &steps, || false).unwrap();
    assert_eq!(checked.first(), steps.first());
    assert_eq!(checked.last(), steps.last());
    assert!(checked.iter().all(|p| (p.z - 3. - p.x / 4.).abs() < 0.001));
    assert!(checked.windows(2).all(|ab| ab[0].distance(ab[1]) <= 4. && room.traverse(ab[0], ab[1]).is_some()));
    let detour = solve(&room, Vec3::new(9., 0., 0.)).unwrap();
    let around = vana_navigation::validate(&room, &detour, || false).unwrap();
    assert!(around.windows(2).all(|ab| room.traverse(ab[0], ab[1]).is_some()));
}

impl Terrain for Room {
    fn height(&self, p: Vec3, _: f32) -> Option<f32> {
        ((0.0..=12.0).contains(&p.x) && p.z.abs() <= 6.).then_some(0.)
    }

    fn traverse(&self, a: Vec3, b: Vec3) -> Option<Vec3> {
        if (a.x - 5.) * (b.x - 5.) <= 0. && a.x != b.x {
            let z = a.z + (b.z - a.z) * (5. - a.x) / (b.x - a.x);
            if !self.opening || z.abs() < 3. {
                return None;
            }
        }
        Some(b)
    }
}

fn solve(room: &Room, end: Vec3) -> Option<Vec<Vec3>> {
    let mut search = Search::new(Vec3::ZERO, vec![Goal { centre: end, tolerance: 0.5 }]);
    assert!(matches!(search.advance(room, Duration::ZERO), Progress::Searching));
    for _ in 0..100 {
        if let Progress::Finished(path) = search.advance(room, Duration::from_millis(1)) {
            return path;
        }
    }
    panic!("finite room did not finish")
}

#[test]
fn goes_around_the_wall_and_checks_the_last_segment() {
    let room = Room { opening: true };
    let end = Vec3::new(7., 0., 0.);
    let path = solve(&room, end).unwrap();
    assert_eq!(path.first(), Some(&Vec3::ZERO));
    assert_eq!(path.last(), Some(&end));
    assert!(path.iter().any(|p| p.z.abs() >= 3.));
    assert!(path.windows(2).all(|ab| room.traverse(ab[0], ab[1]).is_some()));
}

#[test]
fn no_guidance_through_a_wall_or_to_an_unreachable_floor() {
    assert!(solve(&Room { opening: false }, Vec3::new(7., 0., 0.)).is_none());
    assert!(solve(&Room { opening: true }, Vec3::new(7., -6., 0.)).is_none());
}

#[test]
fn a_candidate_must_pass_the_walking_check_even_after_a_repair() {
    let room = Room { opening: true };
    let start = Vec3::new(3., 0., 2.);
    let end = Vec3::new(7., 0., 2.);
    let preview = [start, end];
    assert!(room.traverse(start, end).is_none());
    let path = vana_navigation::validate(&room, &preview, || false).unwrap();
    assert_eq!(path.first(), Some(&start));
    assert_eq!(path.last(), Some(&end));
    assert!(path.windows(2).all(|ab| room.traverse(ab[0], ab[1]).is_some()));
    assert!(vana_navigation::validate(&Room { opening: false }, &preview, || false).is_none());
    assert!(vana_navigation::validate(&room, &preview, || true).is_none());
}
