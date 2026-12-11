//! 凭据读取的进程内缓存。
//!
//! macOS 钥匙串每次 `get_password` 都是一次受 ACL 保护的访问：命中的是**代码签名身份**
//! （cdhash），而不是「用户点过允许」这件事。岛仔是 ad-hoc 签名，重新构建后即使源码
//! 只改一个字符，cdhash 也会变，系统就把它当成另一个程序，于是「始终允许」记录的授权
//! 全部失效，用户再输一次密码，下次构建又失效。
//!
//! 更糟的是读取位置：`App::nos_config()` / `sync_config()` 之类会被 `reconcile_modules`
//! **每帧**调用，界面每帧还会再读一次判断「是否已保存」。一秒几十次访问会不断积累成
//! 一串弹窗，用户点「始终允许」的速度永远追不上新弹窗出现的速度，表现为「反复出现」。
//!
//! 这个模块把读取收敛成「一个进程里最多几次」：
//! - 读到值 / 确认没有条目 → 长期缓存，不再碰钥匙串；
//! - 写入、删除 → 立即更新或失效缓存；
//! - 读取失败（被拒绝、钥匙串上锁）→ 短暂冷却，冷却期内直接返回同一次失败，
//!   不触发新弹窗；冷却结束后才允许再试一次，避免把一次临时拒绝变成永久不可用。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 读取失败后多久允许再碰一次钥匙串。
///
/// 太长会让用户改完钥匙串（解锁、重新授权）后必须重启岛仔才能生效；
/// 太短又会重新陷入连续弹窗。5 分钟足够用户处理完一次授权。
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(300);

#[derive(Clone)]
enum Cached {
    /// 已读到凭据内容。
    Value(String),
    /// 明确没有条目（`NoEntry`），不必反复查询。
    Missing,
    /// 上次读取失败，在 `until` 之前直接复用这个结果。
    Failed { message: String, until: Instant },
}

fn entries() -> &'static Mutex<HashMap<String, Cached>> {
    static ENTRIES: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    ENTRIES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(service: &str, account: &str) -> String { format!("{service}\u{1}{account}") }

/// 取得缓存值；`None` 表示需要调用方真正去读钥匙串。
fn lookup(service: &str, account: &str) -> Option<Result<String, String>> {
    let table = entries().lock().ok()?;
    match table.get(&key(service, account))? {
        Cached::Value(value) => Some(Ok(value.clone())),
        Cached::Missing => Some(Err(missing_message())),
        Cached::Failed { message, until } => {
            if Instant::now() < *until { Some(Err(message.clone())) } else { None }
        }
    }
}

/// `NoEntry` 的文案由调用方决定（各模块对「没配过」的措辞不同），这里用哨兵值区分。
pub const MISSING: &str = "\u{0}missing";

fn missing_message() -> String { MISSING.to_string() }

/// 读取凭据，优先用缓存。
///
/// `read` 只在缓存未命中时调用。返回 `Ok(MISSING)` 表示确认没有条目。
pub fn get<F>(service: &str, account: &str, read: F) -> Result<String, String>
where
    F: FnOnce() -> Result<String, String>,
{
    if let Some(hit) = lookup(service, account) { return hit; }
    match read() {
        Ok(value) => {
            if let Ok(mut table) = entries().lock() {
                table.insert(key(service, account), Cached::Value(value.clone()));
            }
            Ok(value)
        }
        // 没有条目是稳定状态：记住它，别再为同一件事反复弹窗。
        Err(message) if message == MISSING => {
            if let Ok(mut table) = entries().lock() {
                table.insert(key(service, account), Cached::Missing);
            }
            Err(message)
        }
        Err(message) => {
            // 被拒绝 / 钥匙串上锁：缓存一段时间，避免一次拒绝引发连续弹窗。
            if let Ok(mut table) = entries().lock() {
                table.insert(key(service, account), Cached::Failed {
                    message: message.clone(),
                    until: Instant::now() + RETRY_AFTER_FAILURE,
                });
            }
            Err(message)
        }
    }
}

/// 只查缓存，不读钥匙串。用于「这一帧要不要显示已保存」这类每帧调用的判断。
pub fn peek(service: &str, account: &str) -> Option<Result<String, String>> {
    lookup(service, account)
}

/// 写入成功后同步缓存，避免写完再读又碰一次钥匙串。
pub fn remember(service: &str, account: &str, value: &str) {
    if let Ok(mut table) = entries().lock() {
        table.insert(key(service, account), Cached::Value(value.to_string()));
    }
}

/// 删除后立刻反映到缓存。
pub fn forget(service: &str, account: &str) {
    if let Ok(mut table) = entries().lock() {
        table.insert(key(service, account), Cached::Missing);
    }
}

/// 授权状态可能变了（例如用户刚在系统里改过钥匙串）时手动失效，下次读取重新查一次。
pub fn invalidate(service: &str, account: &str) {
    if let Ok(mut table) = entries().lock() {
        table.remove(&key(service, account));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// 测试之间互不影响：每个用例用独立的 service 名。
    fn unique(tag: &str) -> String { format!("Daozai.Test.{tag}.{}", std::process::id()) }

    #[test]
    fn reads_keychain_once_then_serves_from_cache() {
        let service = unique("once");
        let calls = Cell::new(0);
        for _ in 0..50 {
            let value = get(&service, "token", || { calls.set(calls.get() + 1); Ok("pat".into()) }).unwrap();
            assert_eq!(value, "pat");
        }
        assert_eq!(calls.get(), 1, "重复读取必须命中缓存，否则每帧都会弹钥匙串授权");
    }

    #[test]
    fn missing_entry_is_remembered() {
        let service = unique("missing");
        let calls = Cell::new(0);
        for _ in 0..20 {
            assert_eq!(get(&service, "token", || { calls.set(calls.get() + 1); Err(MISSING.into()) }), Err(MISSING.into()));
        }
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn failure_is_cooled_down_instead_of_retried_every_frame() {
        let service = unique("cool");
        let calls = Cell::new(0);
        let denied = || { calls.set(calls.get() + 1); Err("用户拒绝".to_string()) };
        assert!(get(&service, "token", denied).is_err());
        for _ in 0..20 { assert!(get(&service, "token", denied).is_err()); }
        assert_eq!(calls.get(), 1, "一次拒绝后应进入冷却，不能每帧重试");
    }

    #[test]
    fn remember_avoids_second_keychain_read_after_save() {
        let service = unique("remember");
        remember(&service, "token", "fresh");
        let calls = Cell::new(0);
        let value = get(&service, "token", || { calls.set(calls.get() + 1); Ok("stale".into()) }).unwrap();
        assert_eq!(value, "fresh");
        assert_eq!(calls.get(), 0, "刚保存过的值直接来自缓存");
    }

    #[test]
    fn forget_marks_entry_missing() {
        let service = unique("forget");
        remember(&service, "token", "value");
        forget(&service, "token");
        let calls = Cell::new(0);
        assert_eq!(get(&service, "token", || { calls.set(calls.get() + 1); Err(MISSING.into()) }), Err(MISSING.into()));
        assert_eq!(calls.get(), 0, "删除后应直接命中「没有条目」");
    }

    #[test]
    fn invalidate_forces_a_fresh_read() {
        let service = unique("invalidate");
        remember(&service, "token", "old");
        invalidate(&service, "token");
        let calls = Cell::new(0);
        let value = get(&service, "token", || { calls.set(calls.get() + 1); Ok("new".into()) }).unwrap();
        assert_eq!(value, "new");
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn peek_never_calls_the_keychain() {
        let service = unique("peek");
        assert!(peek(&service, "token").is_none());
        remember(&service, "token", "cached");
        assert_eq!(peek(&service, "token"), Some(Ok("cached".into())));
    }

    #[test]
    fn services_do_not_share_entries() {
        let a = unique("a");
        let b = unique("b");
        remember(&a, "token", "value-a");
        assert_eq!(peek(&b, "token"), None);
    }

    #[test]
    fn accounts_within_a_service_do_not_share_entries() {
        let service = unique("accounts");
        remember(&service, "one@example.com", "pw-one");
        assert_eq!(peek(&service, "two@example.com"), None);
    }
}