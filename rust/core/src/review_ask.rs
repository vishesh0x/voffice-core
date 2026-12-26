//! When an app asks a person to rate it in the store. The rule is the same in each app and holds back: a person must have
//! used the app on some days and with some files, "Not now" gives a long rest, there are three times at most, and after
//! "Rate" or "Don't show again" the app never asks again.
//!
//! The app keeps the state as one text and gives the day as a count of days (the local date), so nothing here reads a clock.

/// Files opened, and days with a file opened, before the first time.
pub const FILES: u32 = 8;
pub const DAYS: u32 = 4;
/// Days since the first file that was opened.
pub const AGE: i64 = 7;
/// Times in all, and the days to wait after the first and the second time.
pub const TIMES: u32 = 3;
pub const REST: [i64; 2] = [60, 120];

/// What the person did with the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Rate,
    NotNow,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReviewAsk {
    files: u32,
    days: u32,
    first: i64,
    last: i64,
    /// How many days the card was there, and the last one.
    shown: u32,
    shown_on: i64,
    /// The person answered the last card.
    answered: bool,
    /// Never again.
    over: bool,
}

impl ReviewAsk {
    /// The state from its text. A damaged text counts as the last word of the person: no card.
    pub fn parse(text: &str) -> ReviewAsk {
        if text.is_empty() {
            return ReviewAsk::default();
        }
        let n: Vec<i64> = text.split(' ').filter_map(|p| p.parse().ok()).collect();
        let small = |v: i64| u32::try_from(v).ok();
        let read = || match n[..] {
            [files, days, first, last, shown, shown_on, answered, over] if text.split(' ').count() == 8 => {
                Some(ReviewAsk { files: small(files)?, days: small(days)?, first, last, shown: small(shown)?, shown_on, answered: answered != 0, over: over != 0 })
            }
            _ => None,
        };
        read().unwrap_or(ReviewAsk { over: true, ..Default::default() })
    }

    pub fn text(&self) -> String {
        let b = |v: bool| i32::from(v);
        format!("{} {} {} {} {} {} {} {}", self.files, self.days, self.first, self.last, self.shown, self.shown_on, b(self.answered), b(self.over))
    }

    /// The person opened a file.
    pub fn opened(&mut self, day: i64) {
        if self.files == 0 {
            self.first = day;
        }
        if self.files == 0 || self.last != day {
            self.days = self.days.saturating_add(1);
        }
        self.last = day;
        self.files = self.files.saturating_add(1);
        // A clock that was wrong for a time must not stop the count for years.
        self.first = self.first.min(day);
        self.shown_on = if self.shown > 0 { self.shown_on.min(day) } else { 0 };
    }

    /// Whether the card shows on this day. A card without an answer stays for its day only.
    pub fn due(&self, day: i64) -> bool {
        if self.over {
            return false;
        }
        if self.shown > 0 && self.shown_on == day {
            return !self.answered;
        }
        let rested = match self.shown {
            0 => true,
            n if n >= TIMES => false,
            n => REST.get(n as usize - 1).is_some_and(|r| day.saturating_sub(self.shown_on) >= *r),
        };
        rested && self.files >= FILES && self.days >= DAYS && day.saturating_sub(self.first) >= AGE
    }

    /// The card is on the screen.
    pub fn shown(&mut self, day: i64) {
        if self.shown == 0 || self.shown_on != day {
            self.shown = self.shown.saturating_add(1);
            self.shown_on = day;
            self.answered = false;
        }
    }

    pub fn answer(&mut self, answer: Answer) {
        self.answered = true;
        self.over |= answer != Answer::NotNow;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A person who opens two files a day from day 100.
    fn used(days: i64) -> ReviewAsk {
        let mut a = ReviewAsk::default();
        for d in 0..days {
            a.opened(100 + d);
            a.opened(100 + d);
        }
        a
    }

    #[test]
    fn a_new_person_is_not_asked() {
        assert!(!ReviewAsk::default().due(100));
        // Many files on one day are not enough, and one file is not either after a year.
        let mut a = ReviewAsk::default();
        (0..50).for_each(|_| a.opened(100));
        assert!(!a.due(100) && !a.due(500));
        let mut b = ReviewAsk::default();
        b.opened(100);
        assert!(!b.due(500));
        assert!(!used(5).due(104), "not before a week");
        assert!(used(5).due(107));
    }

    #[test]
    fn not_now_gives_a_long_rest_and_three_times_are_all() {
        let mut a = used(8);
        let mut day = 108;
        let mut on = Vec::new();
        for _ in 0..1000 {
            a.opened(day);
            if a.due(day) {
                a.shown(day);
                a.answer(Answer::NotNow);
                assert!(!a.due(day), "gone at once");
                on.push(day);
            }
            day += 1;
        }
        assert_eq!(on, vec![108, 168, 288]);
    }

    #[test]
    fn rate_and_never_are_for_good() {
        for answer in [Answer::Rate, Answer::Never] {
            let mut a = used(8);
            a.shown(108);
            a.answer(answer);
            let mut a = ReviewAsk::parse(&a.text());
            for day in 108..3000 {
                a.opened(day);
                assert!(!a.due(day));
            }
        }
    }

    #[test]
    fn a_card_without_an_answer_stays_for_its_day() {
        let mut a = used(8);
        a.shown(108);
        a.shown(108);
        assert!(a.due(108), "still there after a look at a file");
        assert!(!a.due(109) && !a.due(167));
        assert!(a.due(168));
        a.shown(168);
        a.shown(288);
        assert!(a.due(288) && !a.due(289) && !a.due(5000));
    }

    #[test]
    fn the_state_is_one_text() {
        let mut a = used(8);
        a.shown(108);
        assert_eq!(ReviewAsk::parse(&a.text()), a);
        assert_eq!(ReviewAsk::parse(""), ReviewAsk::default());
        for bad in ["x", "1 2 3", "1 2 3 4 5 6 7 8 9", "-1 2 3 4 5 6 7 8", "1 2 3 4 5 6 seven 0"] {
            let mut b = ReviewAsk::parse(bad);
            (0..20).for_each(|d| b.opened(d));
            assert!(!b.due(400), "{bad}");
        }
    }

    #[test]
    fn a_clock_that_was_wrong_does_no_harm() {
        let mut a = ReviewAsk::default();
        a.opened(90_000);
        for d in 100..110 {
            a.opened(d);
        }
        assert!(a.due(110));
        a.shown(90_000);
        a.answer(Answer::NotNow);
        a.opened(111);
        assert!(!a.due(112) && a.due(171));
    }
}
