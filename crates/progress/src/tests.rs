use super::*;
use hanstat_stats::stats;
use hanstat_sync::lan::{RekeyTombstone, SyncSession, SyncTombstones};
const FIXTURE: &str = include_str!("fixture.json");
fn data() -> Snapshot {
    serde_json::from_str(FIXTURE).unwrap()
}
#[test]
fn overview_matches_daily_tracker() {
    let f: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    let mut s = data();
    let o = s.overview(&ProgressScope::default()).unwrap();
    assert_eq!(o.today.ms, f["expected_today_ms"]);
    assert_eq!(o.week.ms, f["expected_week_ms"]);
    assert_eq!(o.lifetime.ms, f["expected_lifetime_ms"]);
    assert_eq!(o.finished, 1);
    assert_eq!(o.daily.points[0].quality, Quality::Unavailable);
    let goals: Vec<_> = f["goals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| stats::Goal {
            from_day: g[0].as_i64().unwrap() as i32,
            minutes: g[1].as_u64().unwrap() as u32,
            chars: 0,
        })
        .collect();
    assert!(stats::goal_in(&goals, 19999).is_none());
    assert!(
        stats::goal_in(&goals, 20000)
            .unwrap()
            .met_values(o.today.ms as f64 / 1000., 0)
    );
    s.listening = false;
    assert_eq!(
        s.overview(&ProgressScope {
            book: Some("book".into()),
            range: None
        })
        .unwrap()
        .today
        .ms,
        120000
    );
    s.language = serde_json::from_value(f["second_language"].clone()).unwrap();
    s.readings.clear();
    s.known = None;
    s.finished.clear();
    let empty = s.overview(&ProgressScope::default()).unwrap();
    assert_eq!(empty.today.quality, Quality::Unavailable);
    assert_ne!(
        MetricId::Volume.definition(o.language).0,
        MetricId::Volume.definition(empty.language).0
    );
    assert!(
        s.validate_unit(MetricId::Volume, MetricId::Volume.definition(o.language).0)
            .is_err()
    );
    assert_eq!(
        ProgressScope::default().move_range(20000, "month"),
        Ok((19971, 20000))
    );
}
#[test]
fn tracker_replay_and_rekey_before_projection() {
    let f: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    let mut tomb = SyncTombstones::default();
    tomb.rekeyed_books.insert(
        f["rekey"][0].as_str().unwrap().into(),
        RekeyTombstone {
            new_id: "book".into(),
            at: 1,
        },
    );
    let row: SyncSession = serde_json::from_value(serde_json::json!({
        "id":f["replayed_session"], "book_id":"old", "book_title":"山", "lang":"zh",
        "day_epoch":20000, "started_secs":1728000000, "ended_secs":1728000180,
        "read_secs":120, "read_chars":100, "listen_secs":60, "listen_chars":50,
        "page_turns":2, "audio_secs_ms":59000, "audio_chars":45
    }))
    .unwrap();
    let mut sessions = vec![row.clone()];
    stats::merge_sync_sessions(&mut sessions, &[row], Some(&tomb));
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].book_id, data().readings[2].book);
    assert_eq!(
        u64::from(sessions[0].read_secs) * 1000,
        data().readings[2].read_ms
    );
    assert_eq!(sessions[0].start_progress_bps, None);
}
#[test]
fn bounded_series_preserve_gaps_and_totals() {
    let mut s = data();
    s.readings[3].day = 19998;
    s.readings[3].read_ms = 0;
    for n in [1, 7, 30, 3653, 36600] {
        let o = s
            .overview(&ProgressScope {
                range: Some((20001 - n, 20000)),
                book: None,
            })
            .unwrap();
        assert!(o.daily.points.len() <= 180 && o.weekly.points.len() <= 52);
        for series in [&o.daily, &o.weekly] {
            assert_eq!(series.points.iter().map(|p| p.ms).sum::<u64>(), o.period.ms);
            assert!(series.points.windows(2).all(|p| p[0].end + 1 == p[1].start));
        }
    }
    let zero = s
        .overview(&ProgressScope {
            range: Some((19998, 19998)),
            book: None,
        })
        .unwrap();
    assert_eq!(zero.period.quality, Quality::Recorded);
    assert_eq!(zero.period.ms, 0);
    assert!(
        s.overview(&ProgressScope {
            range: Some((20000, 19999)),
            book: None
        })
        .is_err()
    );
}
