#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LogStamp {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub min: u8,
    pub sec: u8,
}

impl LogStamp {
    pub fn saturating_secs_after(self, earlier: LogStamp) -> u64 {
        self.to_unix().saturating_sub(earlier.to_unix())
    }

    pub fn unix(self) -> u64 {
        self.to_unix()
    }

    fn to_unix(self) -> u64 {
        let days = days_from_civil(self.year, self.month as i32, self.day as i32);
        let secs = days * 86400 + self.hour as i64 * 3600 + self.min as i64 * 60 + self.sec as i64;
        secs.max(0) as u64
    }
}

fn days_from_civil(year: i32, month: i32, day: i32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp as u64 + 2) / 5 + day as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era as i64 * 146097 + doe as i64 - 719468
}

pub fn split_header(line: &str) -> Option<(LogStamp, &str)> {
    let line = line.strip_prefix('[')?;
    let (inside, rest) = line.split_once(']')?;
    let mut parts = inside.split_whitespace();
    let _weekday = parts.next()?;
    let month = month_num(parts.next()?)?;
    let day: u8 = parts.next()?.parse().ok()?;
    let clock = parts.next()?;
    let year: i32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let mut hm = clock.split(':');
    let hour: u8 = hm.next()?.parse().ok()?;
    let min: u8 = hm.next()?.parse().ok()?;
    let sec: u8 = hm.next()?.parse().ok()?;
    if hm.next().is_some() || day == 0 || day > 31 || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let msg = rest.trim_start();
    Some((
        LogStamp { year, month, day, hour, min, sec },
        msg,
    ))
}

fn month_num(name: &str) -> Option<u8> {
    Some(match name {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_seconds_apart() {
        let (a, msg) = split_header("[Mon Oct 26 00:00:00 2026] You hit a bat.").unwrap();
        assert_eq!(msg, "You hit a bat.");
        let (b, _) = split_header("[Mon Oct 26 00:00:08 2026] later").unwrap();
        assert_eq!(b.saturating_secs_after(a), 8);
    }

    #[test]
    fn padded_day_and_next_midnight() {
        let (a, _) = split_header("[Thu Jan  1 00:00:00 1970] x").unwrap();
        assert_eq!(a.saturating_secs_after(a), 0);
        let (b, _) = split_header("[Mon Oct 26 23:59:58 2026] x").unwrap();
        let (c, _) = split_header("[Tue Oct 27 00:00:06 2026] x").unwrap();
        assert_eq!(c.saturating_secs_after(b), 8);
    }

    #[test]
    fn line_without_header_is_absent() {
        assert!(split_header("You hit a bat.").is_none());
    }
}
