use super::*;
fn item<'a>(id: &'a str, known: f64, hits: &[(usize, u64)]) -> Item<'a> {
    Item {
        id,
        series: None,
        known,
        hits: hits.to_vec(),
    }
}
fn ids<'a>(items: &[Item<'a>], started: usize, keep: bool, floor: f64) -> Vec<&'a str> {
    order(items, &[1.; 8], started, keep, floor)
        .into_iter()
        .map(|i| items[i].id)
        .collect()
}
#[test]
fn progress_reinforce_prefers_new_repetition() {
    // b repeats two words, c the same two more often, d two others.
    let v = [
        item("a", 95., &[]),
        item("b", 95., &[(0, 2), (1, 2)]),
        item("c", 95., &[(0, 9), (1, 9)]),
        item("d", 95., &[(2, 3), (3, 3)]),
    ];
    // After c, b adds little: the scores are worked out again.
    assert_eq!(ids(&v, 0, false, 85.), ["c", "d", "b", "a"]);
    assert_eq!(
        ids(&v, 1, false, 85.),
        ["a", "c", "d", "b"],
        "a started book stays first"
    );
}
#[test]
fn progress_reinforce_keeps_limits_and_series() {
    let mut v = [
        item("a", 95., &[(0, 1)]),
        item("b", 70., &[(0, 9), (1, 9)]),
        item("c", 80., &[]),
        item("d", 90., &[(1, 1), (2, 1)]),
    ];
    // Hard books wait, the easier of them first.
    assert_eq!(ids(&v, 0, false, 85.), ["d", "a", "c", "b"]);
    assert_eq!(ids(&v, 0, false, 60.)[0], "b");
    // The second volume scores best, but the first comes before it.
    v[0].series = Some((4, vec![2]));
    v[0].hits = vec![(0, 9), (3, 9)];
    v[2].series = Some((4, vec![1]));
    v[2].known = 95.;
    assert_eq!(ids(&v, 0, false, 85.), ["d", "c", "a", "b"]);
    v[2].hits = vec![(4, 20), (5, 20)];
    assert_eq!(ids(&v, 0, true, 85.), ["c", "a", "d", "b"], "kept together");
}
#[test]
fn progress_reinforce_ties_are_the_same_everywhere() {
    let v = [
        item("c", 90., &[(0, 1)]),
        item("b", 90., &[(1, 1)]),
        item("a", 90., &[(2, 1)]),
        item("z", 91., &[(3, 1)]),
    ];
    assert_eq!(ids(&v, 0, false, 85.), ["z", "a", "b", "c"]);
    let back = v
        .iter()
        .rev()
        .map(|i| item(i.id, i.known, &i.hits))
        .collect::<Vec<_>>();
    assert_eq!(ids(&back, 0, false, 85.), ["z", "a", "b", "c"]);
}
