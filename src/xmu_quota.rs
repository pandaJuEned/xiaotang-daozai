//! 厦大 token 平台额度（token.xmu.edu.cn）：只读余额与消耗，不改任何远端数据。
//!
//! **为什么单独一个模块**：这个平台不是 New API / One API / Sub2API 任何一种，
//! 现有中转站适配器都不适用。它把两种凭据严格分开：
//! - `sk-` 开头的 API Key 只能调 `/v1/*` 做题，
//! - 额度挂在 `/api/admin/*` 下，只认**登录会话 JWT**。
//! 所以这里读的是会话令牌，不是 API Key。
//!
//! **为什么不需要 VPN**：`token.xmu.edu.cn` 解析到私网地址（172.27.x.x），
//! 只有校园网内可达。岛仔跑在校园网内的机器上，直接访问即可；
//! NOS 服务器在公网，由岛仔把结果经 presence 心跳带过去，服务器不需要触达私网。
//!
//! 会话没有 refresh token，过期后只能重新登录。这里遇到 401 给出明确指引，
//! 而不是把它报成网络错误。

use std::io::Read;

use serde_json::Value;

use std::path::PathBuf;

use super::{Account, Config, Provider, Snapshot, Window};

const BASE: &str = "https://token.xmu.edu.cn";
const LOGIN_HINT: &str = "厦大额度会话已过期：请重新登录 token.xmu.edu.cn/console，\
并在浏览器控制台执行 localStorage.getItem('llm_admin_token') 后重新连接";

/// 令牌形态校验：只做基本形状检查，避免把 API Key 或空串当会话用。
///
/// 会话是 HS256 JWT（`eyJ...` 开头、两段点分）。`sk-` 开头的 API Key 明确拒绝，
/// 并说明原因——它调不了额度接口，放进来只会得到 401。
pub fn validate_token(raw: &str) -> Result<String, String> {
    let token = raw.trim();
    if token.is_empty() {
        return Err("请粘贴厦大会话令牌".into());
    }
    if token.len() > 8192 || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("令牌里有空白或控制字符，可能是复制时多带了内容".into());
    }
    if token.starts_with("sk-") {
        return Err("这是 API Key，只能用来调模型，查不了额度。\
请改用浏览器登录后的会话令牌（localStorage 里的 llm_admin_token）"
            .into());
    }
    if !token.starts_with("eyJ") || token.matches('.').count() != 2 {
        return Err("令牌格式不对：应是浏览器里的会话令牌（eyJ 开头的三段式 JWT）".into());
    }
    Ok(token.to_string())
}

const SERVICE: &str = "Daozai.XmuToken";

/// 会话令牌进系统凭据库：Windows 凭据管理器 / macOS 钥匙串。
///
/// 令牌等价于「已登录」，所以不能落进配置文件。读取走 `secret_cache`：
/// macOS 每读一次钥匙串都可能弹授权框，而额度是定时刷新的，不缓存会反复弹。
#[cfg(any(windows, target_os = "macos"))]
fn credential(slot: &str) -> Result<keyring::Entry, String> {
    #[cfg(target_os = "macos")] const STORE: &str = "钥匙串";
    #[cfg(windows)] const STORE: &str = "Windows 凭据管理器";
    keyring::Entry::new(SERVICE, slot).map_err(|_| format!("无法打开{STORE}"))
}

#[cfg(any(windows, target_os = "macos"))]
fn store_save(slot: &str, token: &str) -> Result<(), String> {
    credential(slot)?
        .set_password(token)
        .map_err(|_| "无法安全保存厦大会话令牌".to_string())?;
    crate::secret_cache::remember(SERVICE, slot, token);
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
fn store_load(slot: &str) -> Result<String, String> {
    crate::secret_cache::get(SERVICE, slot, || {
        credential(slot)?
            .get_password()
            .map_err(|_| LOGIN_HINT.to_string())
    })
    .map_err(|error| if error == crate::secret_cache::MISSING { LOGIN_HINT.to_string() } else { error })
}

#[cfg(any(windows, target_os = "macos"))]
fn store_delete(slot: &str) {
    if let Ok(entry) = credential(slot) {
        let _ = entry.delete_credential();
    }
    crate::secret_cache::forget(SERVICE, slot);
}

#[cfg(not(any(windows, target_os = "macos")))]
fn store_save(_slot: &str, _token: &str) -> Result<(), String> {
    Err("当前系统不支持安全保存会话令牌".into())
}
#[cfg(not(any(windows, target_os = "macos")))]
fn store_load(_slot: &str) -> Result<String, String> {
    Err("当前系统不支持读取会话令牌".into())
}
#[cfg(not(any(windows, target_os = "macos")))]
fn store_delete(_slot: &str) {}

fn get(agent: &ureq::Agent, token: &str, path: &str) -> Result<Value, (String, u64)> {
    let response = agent
        .get(&format!("{BASE}{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/json")
        .set("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Daozai")
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(401 | 403, _) => (LOGIN_HINT.to_string(), 0),
            ureq::Error::Status(code, _) => (format!("厦大额度服务返回 {code}，请稍后重试"), 60),
            _ => ("无法连接 token.xmu.edu.cn：请确认这台电脑在校园网或校园 VPN 内".into(), 30),
        })?;
    let mut body = String::new();
    response
        .into_reader()
        .take(1024 * 1024)
        .read_to_string(&mut body)
        .map_err(|_| ("读取厦大额度响应失败".to_string(), 30))?;
    let value: Value = serde_json::from_str(&body)
        .map_err(|_| ("厦大额度服务返回了非 JSON 内容".to_string(), 60))?;
    if value["code"].as_i64() != Some(0) {
        let message = value["message"].as_str().unwrap_or("未知错误");
        // 401 也可能以业务码形式出现，按过期处理更贴近实际。
        if value["code"].as_i64() == Some(401) {
            return Err((LOGIN_HINT.to_string(), 0));
        }
        return Err((format!("厦大额度服务：{message}"), 60));
    }
    Ok(value["data"].clone())
}

/// 解析两个接口的响应。拆成纯函数，便于用真实抓包做回归（不联网）。
///
/// - `/api/admin/auth/me` 给余额与总额；
/// - `/api/admin/console/overview` 给今日/本月消耗与趋势。
///
/// 两者都缺时返回错误，不编造 0——「读不到」和「真的是 0」必须能区分开。
pub fn parse(profile: &Value, overview: &Value) -> Result<Snapshot, String> {
    let balance = profile["quotaBalance"].as_f64();
    let total = profile["quotaTotal"].as_f64();
    let (balance, total) = match (balance, total) {
        (Some(balance), Some(total)) if total > 0.0 => (balance, total),
        _ => return Err("厦大账号没有返回额度余额，可能未分配额度".into()),
    };

    let percent = ((balance * 100.0 / total).clamp(0.0, 100.0)) as f32;

    let today = overview["stats"]["todayCostYuan"].as_f64();
    let month = overview["stats"]["monthCostYuan"].as_f64();

    let plan = profile["deptName"]
        .as_str()
        .map(|name| name.replace("（国家示范性微电子学院）", ""))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "厦大 token".into());

    // 余额型额度用 relay::Quota 表达：界面据此显示「余额 8.88 元 / 已用 14.21 元」，
    // 而不是把它硬塞进周期窗口（预充值额度没有周期概念）。
    let quota = crate::quota::relay::Quota {
        source: "厦大 token".into(),
        amounts: vec![crate::quota::relay::Amount {
            scope: crate::quota::relay::Scope::Account,
            label: "余额".into(),
            unit: "元".into(),
            remaining: Some(balance),
            limit: Some(total),
            used: Some((total - balance).max(0.0)),
            unlimited: false,
        }],
        // 预充值额度没有到期时刻；这里留空，界面不显示「到期」。
        expires_at: None,
    };

    // 今日/本月消耗作为附加窗口：label 自带文案，界面按「标签 + 数值」显示，
    // seconds 留 None 表示不是周期额度（不参与常驻栏的环形进度）。
    let mut extra = Vec::new();
    if let Some(today) = today {
        extra.push(Window {
            label: "今日消耗".into(),
            seconds: None,
            remaining: 0.0,
            reset: None,
            amount: Some(crate::quota::Amount::new(today, today.max(0.01))),
        });
    }
    if let Some(month) = month {
        extra.push(Window {
            label: "本月消耗".into(),
            seconds: None,
            remaining: 0.0,
            reset: None,
            amount: Some(crate::quota::Amount::new(month, month.max(0.01))),
        });
    }

    Ok(Snapshot {
        plan,
        windows: vec![Window {
            label: "总额度".into(),
            // 预充值额度没有周期：秒数与重置时刻都留空，界面显示「未知」而不是瞎猜。
            seconds: None,
            remaining: percent,
            reset: None,
            // 有数值时界面显示「8.88 / 23.09」而不是百分比。
            amount: Some(crate::quota::Amount::new(balance, total)),
        }],
        extra,
        relay: Some(quota),
        at: chrono::Utc::now().timestamp(),
        ..Default::default()
    })
}

/// 拉取一次额度。`account.slot` 里存的是会话令牌（与其它来源一样走系统凭据库）。
pub fn fetch(agent: &ureq::Agent, account: &Account) -> Result<Snapshot, (String, u64)> {
    let slot = account
        .slot
        .as_deref()
        .ok_or(("请先连接厦大 token 账号".to_string(), 0))?;
    let token = store_load(slot)
        .map_err(|error| (error, 0))?;
    let profile = get(agent, &token, "/api/admin/auth/me")?;
    let overview = get(agent, &token, "/api/admin/console/overview")?;
    parse(&profile, &overview).map_err(|error| (error, 0))
}

/// 保存会话令牌。`slot` 由令牌指纹决定，换账号不会串用。
pub fn save_session(token: &str) -> Result<String, String> {
    let token = validate_token(token)?;
    let slot = slot_of(&token);
    store_save(&slot, &token)?;
    Ok(slot)
}

/// 令牌指纹：取 JWT 里 `sub`（学号/工号）与整串哈希，既稳定又不泄露内容。
pub fn slot_of(token: &str) -> String {
    let subject = token
        .split('.')
        .nth(1)
        .and_then(|payload| {
            use base64::engine::general_purpose::URL_SAFE_NO_PAD;
            use base64::Engine;
            // JWT 的 payload 本来就不带 `=` 填充，直接用 NO_PAD 解码；
            // 手动补 `=` 反而会被这个解码器拒绝（它只接受无填充输入）。
            let raw = URL_SAFE_NO_PAD.decode(payload.as_bytes()).ok()?;
            let value: Value = serde_json::from_slice(&raw).ok()?;
            value["sub"].as_str().map(str::to_string)
        })
        .unwrap_or_default();
    let digest = ring::digest::digest(&ring::digest::SHA256, token.as_bytes());
    let hex: String = digest.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect();
    if subject.is_empty() {
        format!("xmu-{hex}")
    } else {
        format!("xmu-{}-{hex}", subject.chars().take(24).collect::<String>())
    }
}

/// 连接账号：验证令牌可用 → 存进系统凭据库 → 写入额度账号配置。
///
/// 做成同步函数（不像其它来源那样起线程轮询浏览器）：这里只需要一次 HTTP 校验，
/// 耗时通常不到一秒，没必要让界面等一个通道。真正慢的是后续的定时刷新，
/// 那部分由 `quota::Service` 统一调度。
pub fn connect(alias: &str, raw_token: String, target: Option<String>) -> Result<String, String> {
    let token = validate_token(&raw_token)?;
    let slot = slot_of(&token);

    // 先验证再落库：令牌无效时不留下任何痕迹，避免配置里多一个永远失败的账号。
    let agent = super::http_agent();
    let profile = get(&agent, &token, "/api/admin/auth/me").map_err(|(error, _)| error)?;
    let overview = get(&agent, &token, "/api/admin/console/overview").map_err(|(error, _)| error)?;
    parse(&profile, &overview)?;

    store_save(&slot, &token)?;

    let label = if alias.trim().is_empty() {
        // 优先用真名，读不到就退回学号，别显示成一串哈希。
        profile["realName"]
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| profile["username"].as_str())
            .unwrap_or("厦大 token")
            .to_string()
    } else {
        alias.trim().to_string()
    };

    let mut next = Config::load();
    if let Some(id) = target {
        // 重新连接已有账号：只换令牌，保留 id 与别名，历史曲线才不会断。
        let Some(account) = next.accounts.iter_mut().find(|a| a.id == id) else {
            return Err("原账号已移除，请重新添加".into());
        };
        account.slot = Some(slot);
        account.enabled = true;
        next.save();
        return Ok("厦大 token 已重新连接".into());
    }

    if next
        .accounts
        .iter()
        .any(|a| a.provider == Provider::Xmu && a.slot.as_deref() == Some(slot.as_str()))
    {
        return Err("这个厦大账号已经添加过了".into());
    }
    let id = format!("xmu-{}", &slot);
    let pinned = next.accounts.is_empty();
    if pinned {
        next.selected = id.clone();
    }
    next.accounts.push(Account {
        id,
        provider: Provider::Xmu,
        alias: label,
        source: PathBuf::new(),
        slot: Some(slot),
        enabled: true,
        pinned,
    });
    next.save();
    Ok("厦大 token 已连接".into())
}

pub fn forget(account: &Account) {
    if let Some(slot) = &account.slot {
        store_delete(slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 真实抓包（已脱敏）：余额 8.88 / 总额 23.09，今日 3.22、本月 14.21。
    fn fixture() -> (Value, Value) {
        (
            json!({
                "userId": 1, "username": "23120", "realName": "测试",
                "deptName": "电子科学与技术学院（国家示范性微电子学院）",
                "walletBalance": 0.0, "quotaBalance": 8.88251892, "quotaTotal": 23.08969548
            }),
            json!({"stats": {"todayCostYuan": 3.21853264, "monthCostYuan": 14.20717656,
                             "topModel": "deepseek-v4.1-flash"}}),
        )
    }

    #[test]
    fn parses_real_capture_into_balance_window() {
        let (profile, overview) = fixture();
        let snapshot = parse(&profile, &overview).unwrap();
        let window = &snapshot.windows[0];
        assert_eq!(window.label, "总额度");
        assert!((window.remaining - 38.47).abs() < 0.05, "剩余百分比：{}", window.remaining);
        let amount = window.amount.as_ref().unwrap();
        assert!((amount.remaining - 8.8825).abs() < 0.001);
        assert!((amount.limit - 23.0897).abs() < 0.001);
        assert!(snapshot.plan.contains("电子科学"), "院系应去掉冗余后缀：{}", snapshot.plan);
        // 余额型额度走 relay，界面才能显示「剩余 x 元，已用 y 元」。
        let relay = snapshot.relay.as_ref().expect("应有 relay 余额");
        let primary = relay.primary().expect("应能取到主余额");
        assert_eq!(primary.unit, "元");
        assert!((primary.remaining.unwrap() - 8.8825).abs() < 0.001);
        assert!((primary.used.unwrap() - 14.2072).abs() < 0.01, "已用应等于总额减余额");
        // 今日与本月消耗作为附加窗口。
        assert!(snapshot.extra.iter().any(|w| w.label.contains("今日消耗")));
        assert!(snapshot.extra.iter().any(|w| w.label.contains("本月消耗")));
    }

    #[test]
    fn missing_balance_is_an_error_not_a_zero() {
        // 「没分配额度」和「余额为 0」必须能区分：前者报错，后者正常显示 0。
        let (mut profile, overview) = fixture();
        profile["quotaBalance"] = Value::Null;
        assert!(parse(&profile, &overview).is_err());

        profile["quotaBalance"] = json!(0.0);
        let snapshot = parse(&profile, &overview).unwrap();
        assert_eq!(snapshot.windows[0].remaining, 0.0);
    }

    #[test]
    fn token_shape_is_validated_with_actionable_messages() {
        assert!(validate_token("").unwrap_err().contains("粘贴"));
        // API Key 是常见误用，必须明确告诉他为什么不行。
        let key_error = validate_token("sk-c9cd5c7ca0000").unwrap_err();
        assert!(key_error.contains("API Key"), "{key_error}");
        assert!(validate_token("not-a-jwt").is_err());
        assert!(validate_token("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig").is_ok());
        // 带空白（复制时常粘进换行）要拒绝，而不是带进请求头里。
        assert!(validate_token(" eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig ").is_ok(), "首尾空白应被裁剪");
        assert!(validate_token("eyJ a.b.c").is_err());
    }

    #[test]
    fn provider_name_roundtrips_through_config() {
        // 配置里按名字存 provider，回读必须还能认出来，否则重启后账号会「消失」。
        let name = Provider::Xmu.name();
        assert_eq!(Provider::parse(name), Some(Provider::Xmu), "按名字应能解析回 Xmu");
        // 英文别名也接受，便于手改配置文件。
        assert_eq!(Provider::parse("xmu"), Some(Provider::Xmu));
        // 不能被其它来源错认：这是新加第 17 项，ALL 的长度要跟上。
        assert_eq!(Provider::ALL.len(), 17);
        assert!(Provider::ALL.contains(&Provider::Xmu));
    }

    #[test]
    fn slot_is_stable_and_carries_the_subject() {
        // payload 是真实的 JWT 体：{"sub":"23120261150418","iat":1700000000}
        let payload = "eyJzdWIiOiIyMzEyMDI2MTE1MDQxOCIsImlhdCI6MTcwMDAwMDAwMH0";
        let token = format!("eyJhbGciOiJIUzI1NiJ9.{payload}.sig");
        let slot = slot_of(&token);
        assert_eq!(slot, slot_of(&token), "同一令牌应得到同一个 slot");
        assert!(slot.starts_with("xmu-23120261150418"), "slot 应带学号前缀：{slot}");
        // 换一个令牌（不同签名）就不能共用 slot，否则换账号会读到旧的额度缓存。
        let other = slot_of(&format!("eyJhbGciOiJIUzI1NiJ9.{payload}.another-signature"));
        assert_ne!(slot, other, "不同令牌不能共用一个 slot");
    }
}
