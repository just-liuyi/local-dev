//! 版本号解析与比较、日期工具。

use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

/// 版本号里排在正式版之前的标记；顺序即先后。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pre {
    Dev(u32),
    Alpha(u32),
    Beta(u32),
    Rc(u32),
    Nightly(u32),
    Release,
}

/// 可比较的版本号：前四段数字 + 预发布标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerKey {
    pub nums: [u32; 4],
    pub pre: Pre,
}

impl Ord for VerKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.nums.cmp(&other.nums).then(self.pre.cmp(&other.pre))
    }
}

impl PartialOrd for VerKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 解析 `3.13.7`、`v24.18.0`、`go1.27.5`、`1.101.0-beta.5`、`3.16.0a2` 等写法。
/// 无法识别的后缀（如 `-x86_64-pc-windows-msvc`）视为正式版。
pub fn parse(version: &str) -> VerKey {
    let s = version.trim();
    let s = s.strip_prefix("go").unwrap_or(s);
    let s = s.strip_prefix('v').unwrap_or(s);
    let bytes = s.as_bytes();
    let mut nums = [0u32; 4];
    let mut n = 0;
    let mut i = 0;
    while i < bytes.len() && n < 4 && bytes[i].is_ascii_digit() {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        nums[n] = s[start..i].parse().unwrap_or(u32::MAX);
        n += 1;
        if i < bytes.len() && bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()
        {
            i += 1;
        } else {
            break;
        }
    }
    VerKey {
        nums,
        pre: parse_pre(&s[i..]),
    }
}

fn parse_pre(rest: &str) -> Pre {
    let lower = rest.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i >= bytes.len() {
        return Pre::Release;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    let word = &lower[start..i];
    let mut j = i;
    while j < bytes.len() && !bytes[j].is_ascii_digit() {
        j += 1;
    }
    let digits = j;
    while j < bytes.len() && bytes[j].is_ascii_digit() {
        j += 1;
    }
    let number = if j > digits {
        lower[digits..j].parse().unwrap_or(0)
    } else {
        0
    };
    match word {
        "a" | "alpha" => Pre::Alpha(number),
        "b" | "beta" => Pre::Beta(number),
        "c" | "rc" | "pre" => Pre::Rc(number),
        "nightly" => Pre::Nightly(number),
        "dev" => Pre::Dev(number),
        _ => Pre::Release,
    }
}

/// 是否为预发布版本。
pub fn is_prerelease(version: &str) -> bool {
    parse(version).pre != Pre::Release
}

/// 公历日期 → 距 1970-01-01 的天数（Howard Hinnant 的算法）。
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 距 1970-01-01 的天数 → 公历日期。
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

fn today_days() -> i64 {
    let secs = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    secs.div_euclid(86400)
}

/// 文件时间 → `YYYY-MM-DD`（UTC）。
pub fn date_of(time: SystemTime) -> String {
    let secs = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    let (y, m, d) = civil_from_days(secs.div_euclid(86400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// 是否形如 `YYYY-MM-DD`。
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, &c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// 距今天多少天；日期格式不对或在未来时返回 `None`。
pub fn days_ago(date: &str) -> Option<i64> {
    if !is_date(date) {
        return None;
    }
    let y: i32 = date[0..4].parse().ok()?;
    let m: u32 = date[5..7].parse().ok()?;
    let d: u32 = date[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days = today_days() - days_from_civil(y, m, d);
    (days >= 0).then_some(days)
}

/// `14-Aug-2025` → `2025-08-14`。
pub fn parse_dmy(s: &str) -> Option<String> {
    let mut parts = s.split('-');
    let d: u32 = parts.next()?.parse().ok()?;
    let m = match parts.next()?.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let y: i32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=31).contains(&d) {
        return None;
    }
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// 距今的文字：今天 / N 天前 / N 个月前 / N 年前。
pub fn age_text(date: &str) -> String {
    let Some(days) = days_ago(date) else {
        return String::new();
    };
    match days {
        0 => "今天".to_string(),
        1..=30 => format!("{days} 天前"),
        31..=364 => format!("{} 个月前", days / 30),
        _ => format!("{} 年前", days / 365),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_orders_versions() {
        let mut v = vec!["1.99.0", "1.100.1", "1.100.0", "1.101.0-beta.5", "1.101.0", "1.102.0-nightly"];
        v.sort_by_key(|s| parse(s));
        assert_eq!(v, ["1.99.0", "1.100.0", "1.100.1", "1.101.0-beta.5", "1.101.0", "1.102.0-nightly"]);
    }

    #[test]
    fn strips_prefixes_and_ignores_host_triples() {
        assert_eq!(parse("v24.18.0").nums, [24, 18, 0, 0]);
        assert_eq!(parse("go1.27.5").nums, [1, 27, 5, 0]);
        assert_eq!(parse("1.95.0-x86_64-pc-windows-msvc"), parse("1.95.0"));
        assert_eq!(parse("3.16.0a2").pre, Pre::Alpha(2));
        assert_eq!(parse("3.14.0rc1").pre, Pre::Rc(1));
        assert!(!is_prerelease("3.13.7"));
        assert!(is_prerelease("v27.0.0-alpha.0.3.0"));
    }

    #[test]
    fn converts_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(2026, 12, 10) - days_from_civil(2026, 12, 8), 2);
        assert_eq!(parse_dmy("14-Aug-2025").as_deref(), Some("2025-08-14"));
        assert_eq!(parse_dmy("07-Sep-2024").as_deref(), Some("2024-09-07"));
        assert!(parse_dmy("xx-Sep-2024").is_none());
        assert!(is_date("2026-12-08"));
        assert!(!is_date("2026/12/08"));
        // 相对今天断言，测试不会随着日期推移而失败。
        let (y, m, d) = civil_from_days(today_days() - 2);
        assert_eq!(days_ago(&format!("{y:04}-{m:02}-{d:02}")), Some(2));
        let (y, m, d) = civil_from_days(today_days() + 1);
        assert_eq!(days_ago(&format!("{y:04}-{m:02}-{d:02}")), None);
    }
}
