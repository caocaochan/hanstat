//! When a day begins. The time zone comes from the app: it changes when the
//! user travels, and twice a year.

pub const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;

/// The present day of the user, which begins at 04:00 unless they chose
/// another time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Today {
    pub now: i64,
    /// Local days since 1970.
    pub day: i32,
    /// Milliseconds in which it began and in which the next one begins. 23
    /// or 25 hours apart when the clocks change.
    pub start: i64,
    pub end: i64,
}

impl Today {
    /// `starts`: minutes after midnight. `offset`: minutes the local time is
    /// ahead of UTC at a moment.
    pub fn new(now: i64, starts: u16, offset: impl Fn(i64) -> i32) -> Self {
        let ahead = |ms: i64| i64::from(offset(ms)) * MINUTE;
        let starts = i64::from(starts) * MINUTE;
        let day = (now + ahead(now) - starts).div_euclid(DAY);
        let begin = |day: i64| {
            let local = day * DAY + starts;
            let guess = local - ahead(local);
            local - ahead(guess)
        };
        Self {
            now,
            day: day as i32,
            // A change of the zone during the day must not put `now` outside.
            start: begin(day).min(now),
            end: begin(day + 1).max(now + 1),
        }
    }

    /// The same exactly, for a log that goes back years.
    pub fn day_at(ms: i64, starts: u16, offset: impl Fn(i64) -> i32) -> i32 {
        let local = ms + (i64::from(offset(ms)) - i64::from(starts)) * MINUTE;
        local.div_euclid(DAY) as i32
    }

    /// The day of another moment. Off by an hour at most when the clocks
    /// changed in between.
    pub fn day_of(&self, ms: i64) -> i32 {
        self.day + (ms - self.start).div_euclid(DAY) as i32
    }
}

/// 0 is Monday.
pub fn weekday(day: i32) -> usize {
    (i64::from(day) + 3).rem_euclid(7) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Local time as (day, hour, minute) with this offset.
    fn at(day: i64, hour: i64, minute: i64, offset: i64) -> i64 {
        day * DAY + (hour * 60 + minute - offset) * MINUTE
    }

    #[test]
    fn begins_at_four() {
        let utc8 = |_: i64| 480;
        let day = |h, m| Today::new(at(20_000, h, m, 480), 240, utc8).day;
        assert_eq!(
            (day(3, 59), day(4, 0), day(23, 59)),
            (19_999, 20_000, 20_000)
        );
        let t = Today::new(at(20_000, 12, 0, 480), 240, utc8);
        assert_eq!(
            (t.start, t.end),
            (at(20_000, 4, 0, 480), at(20_001, 4, 0, 480))
        );
        assert_eq!((t.day_of(t.start - 1), t.day_of(t.end)), (19_999, 20_001));
        assert_eq!(Today::new(at(20_000, 0, 0, 480), 0, utc8).day, 20_000);
    }

    #[test]
    fn clocks_change() {
        // To summer time at 02:00 of day 20_000 and back at 03:00 of 20_200.
        let (spring, autumn) = (at(20_000, 2, 0, 60), at(20_200, 3, 0, 120));
        let berlin = move |ms: i64| {
            if (spring..autumn).contains(&ms) {
                120
            } else {
                60
            }
        };
        let before = Today::new(at(19_999, 12, 0, 60), 240, berlin);
        assert_eq!((before.day, before.end), (19_999, at(20_000, 4, 0, 120)));
        assert_eq!(before.end - before.start, 23 * DAY / 24);
        let after = Today::new(before.end, 240, berlin);
        assert_eq!((after.day, after.start), (20_000, before.end));
        let long = Today::new(at(20_199, 12, 0, 120), 240, berlin);
        assert_eq!(long.end - long.start, 25 * DAY / 24);
        // Every moment of the change belongs to one day, in order.
        for change in [spring, autumn] {
            let days = (-300..300).map(|m| Today::new(change + m * MINUTE, 240, berlin));
            let days: Vec<Today> = days.collect();
            assert!(days.iter().all(|t| t.start <= t.now && t.now < t.end));
            assert!(
                days.windows(2)
                    .all(|w| (0..=1).contains(&(w[1].day - w[0].day)))
            );
        }
    }

    #[test]
    fn weekdays() {
        // 25 December 2026 is a Friday.
        assert_eq!((weekday(0), weekday(20_812), weekday(-3)), (3, 4, 0));
    }
}
