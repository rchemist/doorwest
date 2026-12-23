//! 키 배정·휴식 정책. 시각은 모두 epoch 초이고 호출자가 준다.
// 출처: rchemist harness glm-proxy(internal/glm/pool.go·limits.go)의 정책을 옮김. 그쪽의 동시 요청
// 상한 학습은 옮기지 않았다.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use serde_json::Value;

/// 리셋 시각을 못 읽었을 때(1113 등) 쉬는 시간.
pub const QUOTA_FALLBACK: f64 = 900.0;
/// 본문이 말해도 이보다 먼 리셋은 믿지 않는다(월 한도까지).
const QUOTA_MAX: f64 = 31.0 * 86_400.0;
/// 오류 본문의 "reset at"은 5시간 창까지만 믿는다(harness `quotaMaxSec`). 주간·월 창은 사용량 조회가 맡는다.
const BODY_RESET_MAX: f64 = 5.0 * 3600.0;
/// z.ai가 오류 본문에 찍는 시각의 시간대(Asia/Shanghai, 서머타임 없음).
const RESET_OFFSET: i64 = 8 * 3600;
const ACTIVE_SESSION: f64 = 900.0;
const AFFINITY_TTL: f64 = 6.0 * 3600.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Limit {
    /// "tokens" · "credits" · "mcp" · 그 밖
    pub kind: String,
    /// "5h" · "1w" · "1mo" 따위
    pub window: String,
    pub percentage: Option<f64>,
    /// epoch 초
    pub reset_at: Option<f64>,
}

#[derive(Default)]
struct Key {
    alias: String,
    secret: String,
    inflight: u32,
    refused_1302: u32,
    quota_until: f64,
    soft_until: f64,
    limits: Vec<Limit>,
    poll_error: Option<String>,
}

#[derive(Serialize)]
pub struct KeyStatus {
    pub alias: String,
    pub resting_sec: u64,
    pub limits: Vec<Limit>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Pool {
    keys: Vec<Key>,
    /// 대화 session_id → (붙은 키 별칭, 마지막 요청 시각)
    affinity: HashMap<String, (String, f64)>,
}

pub type Shared = Arc<Mutex<Pool>>;

/// 패닉 하나가 프록시 전체를 멈추지 않게 한다.
pub fn lock(pool: &Shared) -> MutexGuard<'_, Pool> {
    pool.lock().unwrap_or_else(|e| e.into_inner())
}

/// 빌린 키. 버리면 진행 중 요청 수를 되돌린다(클라이언트가 끊어도).
pub struct Lease {
    pool: Shared,
    pub alias: String,
    pub secret: String,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(key) = lock(&self.pool).key_mut(&self.alias) {
            key.inflight = key.inflight.saturating_sub(1);
        }
    }
}

impl Pool {
    fn key_mut(&mut self, alias: &str) -> Option<&mut Key> {
        self.keys.iter_mut().find(|k| k.alias == alias)
    }

    /// 키 목록을 갈아끼운다. 별칭과 값이 그대로인 키는 휴식·한도 상태를 잇는다.
    pub fn replace(&mut self, mut found: Vec<(String, String)>) {
        found.sort();
        let mut old = std::mem::take(&mut self.keys);
        self.keys = found
            .into_iter()
            .map(|(alias, secret)| {
                match old
                    .iter()
                    .position(|k| k.alias == alias && k.secret == secret)
                {
                    Some(i) => old.swap_remove(i),
                    None => Key {
                        alias,
                        secret,
                        ..Key::default()
                    },
                }
            })
            .collect();
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn secrets(&self) -> Vec<(String, String)> {
        self.keys
            .iter()
            .map(|k| (k.alias.clone(), k.secret.clone()))
            .collect()
    }

    /// 세션은 제 키에 붙인다(프롬프트 캐시). 새 세션은 최근 활성 세션·진행 요청이 가장 적은 키.
    pub fn choose(
        pool: &Shared,
        sid: Option<&str>,
        exclude: &HashSet<String>,
        now: f64,
    ) -> Option<Lease> {
        let mut p = lock(pool);
        if p.affinity.len() > 5000 {
            p.affinity.retain(|_, (_, seen)| now - *seen < AFFINITY_TTL);
        }
        let home = sid
            .and_then(|s| p.affinity.get(s))
            .map(|(alias, _)| alias.clone());
        let usable =
            |k: &Key| !exclude.contains(&k.alias) && now >= k.quota_until && now >= k.soft_until;
        let mut active: HashMap<&str, u32> = HashMap::new();
        for (alias, seen) in p.affinity.values() {
            if now - seen < ACTIVE_SESSION {
                *active.entry(alias).or_default() += 1;
            }
        }
        let own = p
            .keys
            .iter()
            .position(|k| Some(&k.alias) == home.as_ref() && usable(k));
        let index = own.or_else(|| {
            p.keys
                .iter()
                .enumerate()
                .filter(|(_, k)| usable(k))
                .min_by_key(|(i, k)| {
                    let load = active.get(k.alias.as_str()).copied().unwrap_or(0);
                    (load, k.inflight, k.refused_1302, *i)
                })
                .map(|(i, _)| i)
        })?;
        // 제 키가 잠깐 쉬거나 이번 요청에서 빠졌을 뿐이면 이 요청만 돌아간다. 제 키가 한도로
        // 막혔거나 없어졌을 때만 다시 붙인다.
        let pin = own.is_some()
            || !home
                .as_ref()
                .is_some_and(|h| p.keys.iter().any(|k| &k.alias == h && k.quota_until <= now));
        let alias = p.keys[index].alias.clone();
        if let Some(sid) = sid {
            let target = match home {
                Some(home) if !pin => home,
                _ => alias.clone(),
            };
            p.affinity.insert(sid.to_string(), (target, now));
        }
        let key = &mut p.keys[index];
        key.inflight += 1;
        let secret = key.secret.clone();
        drop(p);
        Some(Lease {
            pool: pool.clone(),
            alias,
            secret,
        })
    }

    /// 같은 키를 다시 빌린다(1302 재시도). 그사이 지워졌으면 None.
    pub fn reacquire(pool: &Shared, alias: &str) -> Option<Lease> {
        let secret = {
            let mut p = lock(pool);
            let key = p.key_mut(alias)?;
            key.inflight += 1;
            key.secret.clone()
        };
        Some(Lease {
            pool: pool.clone(),
            alias: alias.to_string(),
            secret,
        })
    }

    pub fn has_alternative(&self, alias: &str, exclude: &HashSet<String>, now: f64) -> bool {
        self.keys.iter().any(|k| {
            k.alias != alias
                && !exclude.contains(&k.alias)
                && now >= k.quota_until
                && now >= k.soft_until
        })
    }

    pub fn quota_exhausted(&mut self, alias: &str, sid: Option<&str>, until: f64) {
        if let Some(key) = self.key_mut(alias) {
            key.quota_until = key.quota_until.max(until);
        }
        if let Some(sid) = sid {
            if self
                .affinity
                .get(sid)
                .is_some_and(|(home, _)| home == alias)
            {
                self.affinity.remove(sid);
            }
        }
    }

    pub fn refused_1302(&mut self, alias: &str) {
        if let Some(key) = self.key_mut(alias) {
            key.refused_1302 += 1;
        }
    }

    /// 1302가 이어질 때 잠깐 쉰다. 세션의 붙은 자리는 그대로 둔다.
    pub fn soft_rest(&mut self, alias: &str, until: f64) {
        if let Some(key) = self.key_mut(alias) {
            key.soft_until = until;
        }
    }

    /// 모든 키가 한도로 쉬면 가장 이른 리셋 시각.
    pub fn all_resting_until(&self, now: f64) -> Option<f64> {
        if self.keys.is_empty() || self.keys.iter().any(|k| k.quota_until <= now) {
            return None;
        }
        self.keys.iter().map(|k| k.quota_until).reduce(f64::min)
    }

    /// 한도로는 안 막힌 키 가운데 가장 먼저 쓸 수 있게 되는 시각(1302 휴식 중).
    pub fn soft_wait(&self, exclude: &HashSet<String>, now: f64) -> Option<f64> {
        self.keys
            .iter()
            .filter(|k| !exclude.contains(&k.alias) && k.quota_until <= now && k.soft_until > now)
            .map(|k| k.soft_until)
            .reduce(f64::min)
    }

    /// 모니터 API 결과. 꽉 찬 토큰·크레딧 창이 있으면 그 리셋까지 쉰다.
    pub fn polled(&mut self, alias: &str, result: Result<Vec<Limit>, String>, now: f64) {
        let Some(key) = self.key_mut(alias) else {
            return;
        };
        match result {
            Ok(limits) => {
                let spent = limits
                    .iter()
                    .filter(|l| l.kind != "mcp" && l.percentage.is_some_and(|p| p >= 100.0))
                    .filter_map(|l| l.reset_at)
                    .filter(|at| *at > now && *at <= now + QUOTA_MAX)
                    .fold(0.0, f64::max);
                if spent > key.quota_until + 60.0 {
                    key.quota_until = spent;
                }
                key.limits = limits;
                key.poll_error = None;
            }
            Err(e) => key.poll_error = Some(e),
        }
    }

    pub fn status(&self, now: f64) -> Vec<KeyStatus> {
        self.keys
            .iter()
            .map(|k| KeyStatus {
                alias: k.alias.clone(),
                resting_sec: (k.quota_until - now).max(0.0).ceil() as u64,
                limits: k.limits.clone(),
                error: k.poll_error.clone(),
            })
            .collect()
    }
}

/// z.ai 오류 본문의 코드(`error.code`, 없으면 메시지의 `[1308]`).
pub fn error_code(body: &[u8]) -> Option<u32> {
    let text = String::from_utf8_lossy(body);
    if let Ok(doc) = serde_json::from_slice::<Value>(body) {
        let error = doc.get("error").unwrap_or(&doc);
        let code = match error.get("code") {
            Some(Value::String(s)) => s.trim().parse().ok(),
            Some(Value::Number(n)) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
            _ => None,
        };
        if code.is_some() {
            return code;
        }
    }
    text.match_indices('[').find_map(|(i, _)| {
        let digits = text.get(i + 1..i + 5)?;
        (text.get(i + 5..i + 6) == Some("]") && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse().ok())?
    })
}

/// 본문의 `reset at YYYY-MM-DD HH:MM:SS`까지(5초 여유). 없거나 이상하면 [`QUOTA_FALLBACK`].
pub fn parse_reset(body: &[u8], now: f64) -> f64 {
    let text = String::from_utf8_lossy(body);
    text.split_once("reset at ")
        .and_then(|(_, rest)| parse_time(rest.get(..19)?))
        .filter(|at| now < *at && *at <= now + BODY_RESET_MAX)
        .map_or(now + QUOTA_FALLBACK, |at| at + 5.0)
}

fn parse_time(s: &str) -> Option<f64> {
    let mut n = s.split(['-', ' ', ':']).map(|p| p.parse::<i64>().ok());
    let mut next = || n.next().flatten();
    let (y, m, d) = (next()?, next()?, next()?);
    let (hh, mm, ss) = (next()?, next()?, next()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // 그레고리력 날짜 → 1970-01-01부터의 날 수(Howard Hinnant의 days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((days * 86_400 + hh * 3600 + mm * 60 + ss - RESET_OFFSET) as f64)
}

/// [`parse_time`]의 반대. 합성한 1308 본문에 같은 꼴로 적는다.
pub fn format_reset(at: f64) -> String {
    let t = at.ceil() as i64 + RESET_OFFSET;
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(names: &[&str]) -> Shared {
        let mut p = Pool::default();
        p.replace(
            names
                .iter()
                .map(|n| (n.to_string(), format!("secret-{n}")))
                .collect(),
        );
        Arc::new(Mutex::new(p))
    }

    #[test]
    fn sessions_stick_and_new_ones_spread() {
        let p = pool(&["a", "b"]);
        let none = HashSet::new();
        let pick = |sid: &str| {
            Pool::choose(&p, Some(sid), &none, 100.0)
                .unwrap()
                .alias
                .clone()
        };
        assert_eq!(pick("s1"), "a");
        assert_eq!(pick("s2"), "b");
        assert_eq!(pick("s1"), "a");
        assert_eq!(pick("s2"), "b");
    }

    #[test]
    fn a_detour_keeps_the_home_but_quota_moves_it() {
        let p = pool(&["a", "b"]);
        let none = HashSet::new();
        let pick = |now: f64| {
            Pool::choose(&p, Some("s"), &none, now)
                .unwrap()
                .alias
                .clone()
        };
        assert_eq!(pick(100.0), "a");
        lock(&p).soft_rest("a", 110.0);
        assert_eq!(pick(101.0), "b");
        assert_eq!(pick(111.0), "a");
        lock(&p).quota_exhausted("a", None, 200.0);
        assert_eq!(pick(112.0), "b");
        assert_eq!(pick(300.0), "b");
    }

    #[test]
    fn leases_count_and_reload_keeps_state() {
        let p = pool(&["a", "b"]);
        let none = HashSet::new();
        let first = Pool::choose(&p, None, &none, 0.0).unwrap();
        let second = Pool::choose(&p, None, &none, 0.0).unwrap();
        assert_eq!((first.alias.as_str(), second.alias.as_str()), ("a", "b"));
        drop(first);
        assert_eq!(Pool::choose(&p, None, &none, 0.0).unwrap().alias, "a");
        lock(&p).quota_exhausted("a", None, 500.0);
        lock(&p).replace(vec![
            ("a".into(), "secret-a".into()),
            ("c".into(), "x".into()),
        ]);
        let status = lock(&p).status(0.0);
        assert_eq!(
            status
                .iter()
                .map(|k| (k.alias.as_str(), k.resting_sec))
                .collect::<Vec<_>>(),
            [("a", 500), ("c", 0)]
        );
        lock(&p).replace(vec![("a".into(), "changed".into())]);
        assert_eq!(lock(&p).status(0.0)[0].resting_sec, 0);
    }

    #[test]
    fn error_codes_and_reset_times() {
        assert_eq!(
            error_code(br#"{"error":{"code":"1308","message":"x"}}"#),
            Some(1308)
        );
        assert_eq!(error_code(br#"{"error":{"code":1302}}"#), Some(1302));
        assert_eq!(
            error_code(br#"{"error":{"message":"[1305][busy]"}}"#),
            Some(1305)
        );
        assert_eq!(error_code("[한도] [1113] no plan".as_bytes()), Some(1113));
        assert_eq!(error_code(b"nothing [12]"), None);

        // 2026-01-01 00:00:00 UTC = 08:00:00 +08:00
        let at = 1_767_225_600.0;
        assert_eq!(format_reset(at), "2026-01-01 08:00:00");
        let body = b"limit reached, reset at 2026-01-01 08:00:00.";
        assert_eq!(parse_reset(body, at - 60.0), at + 5.0);
        assert_eq!(parse_reset(body, at + 60.0), at + 60.0 + QUOTA_FALLBACK);
        assert_eq!(parse_reset(b"no time", 10.0), 10.0 + QUOTA_FALLBACK);
    }

    #[test]
    fn a_full_window_from_the_monitor_rests_the_key() {
        let p = pool(&["a"]);
        let limit = |kind: &str, percentage| Limit {
            kind: kind.into(),
            window: "1w".into(),
            percentage: Some(percentage),
            reset_at: Some(5000.0),
        };
        lock(&p).polled(
            "a",
            Ok(vec![limit("mcp", 100.0), limit("tokens", 99.0)]),
            1000.0,
        );
        assert_eq!(lock(&p).status(1000.0)[0].resting_sec, 0);
        lock(&p).polled("a", Ok(vec![limit("tokens", 100.0)]), 1000.0);
        assert_eq!(lock(&p).all_resting_until(1000.0), Some(5000.0));
    }
}
