use super::{invalid, zone::Zone};
use chrono::{DateTime, Datelike, Timelike};
use std::io::Result;

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
const DAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

struct Field {
    bits: u64,
    wildcard: bool,
}

impl Field {
    fn parse(input: &str, min: u32, max: u32, names: &[&str]) -> Result<Self> {
        let number = |s: &str| -> Result<u32> {
            names
                .iter()
                .position(|name| name.eq_ignore_ascii_case(s))
                .map(|i| min + i as u32)
                .or_else(|| s.parse().ok())
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| invalid("invalid cron value"))
        };
        let mut field = Self {
            bits: 0,
            wildcard: false,
        };
        for item in input.split(',') {
            let (range, step) = match item.split_once('/') {
                Some((range, step)) => (
                    range,
                    step.parse::<usize>()
                        .ok()
                        .filter(|step| *step > 0)
                        .ok_or_else(|| invalid("invalid cron step"))?,
                ),
                None => (item, 1),
            };
            let (from, to) = match range {
                "*" | "?" => {
                    field.wildcard |= step == 1;
                    (min, max)
                }
                _ => match range.split_once('-') {
                    Some((from, to)) => (number(from)?, number(to)?),
                    None => (
                        number(range)?,
                        if item.contains('/') {
                            max
                        } else {
                            number(range)?
                        },
                    ),
                },
            };
            if from > to {
                return Err(invalid("invalid cron range"));
            }
            for n in (from..=to).step_by(step) {
                field.bits |= 1 << n;
            }
        }
        Ok(field)
    }
    fn has(&self, n: u32) -> bool {
        self.bits & (1 << n) != 0
    }
}

pub fn next(expr: &str, zone: &mut Zone, now: i64) -> Result<i64> {
    let fields: Vec<_> = expr.split_whitespace().collect();
    let [minutes, hours, days, months, weekdays] = fields.as_slice() else {
        return Err(invalid("expected five cron fields"));
    };
    let minutes = Field::parse(minutes, 0, 59, &[])?;
    let hours = Field::parse(hours, 0, 23, &[])?;
    let days = Field::parse(days, 1, 31, &[])?;
    let months = Field::parse(months, 1, 12, &MONTHS)?;
    let weekdays = Field::parse(weekdays, 0, 6, &DAYS)?;
    let local = now
        .checked_add(zone.offset(now)?)
        .and_then(|s| DateTime::from_timestamp(s, 0))
        .ok_or_else(|| invalid("invalid clock"))?;
    let mut date = local.date_naive();
    for _ in 0..(366 * 8) {
        let dom = days.has(date.day());
        let dow = weekdays.has(date.weekday().num_days_from_sunday());
        let matches = if days.wildcard || weekdays.wildcard {
            dom && dow
        } else {
            dom || dow
        };
        if months.has(date.month()) && matches {
            let start = if date == local.date_naive() {
                local.hour() * 60 + local.minute() + 1
            } else {
                0
            };
            for h in (start / 60..24).filter(|&h| hours.has(h)) {
                for m in (0..60).filter(|&m| h * 60 + m >= start && minutes.has(m)) {
                    let wall = date.and_hms_opt(h, m, 0).unwrap().and_utc().timestamp();
                    let instant = zone.resolve(wall)?;
                    if instant > now {
                        return Ok(instant);
                    }
                }
            }
        }
        date = date.succ_opt().ok_or_else(|| invalid("calendar limit"))?;
    }
    Err(invalid("cron has no future occurrence"))
}
