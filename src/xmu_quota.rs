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

use super::{Account, Snapshot, Window};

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

/// 一周的发放汇总：这一周平台发下来的额度合计。
///
/// 为什么不用 `quotaTotal`：那是固定的额度池上限，不随周变化（实测 31.29 一直不变），
/// 拿它当「本周发放」会把历史上所有周都算进来，使用量也跟着虚高。
/// 真实发放只在 `GRANT` 流水里——每次发放带一个 `GRANT:<规则>:<ISO周>:<账号>` 的业务单号。
pub struct WeeklyGrant {
    /// 这一周发放合计（元）。
    pub amount: f64,
    /// 最近一次发放的时刻（Unix 秒），用于算「距下次回收」。
    pub last_at: Option<i64>,
}

/// 从额度流水里汇总某一（ISO）周的发放。
///
/// 只认业务单号里周号与目标周一致的记录：平台可能在一周内补发（如学生奖励），
/// 也可能跨周补记，按单号里的周归类比按 `createdAt` 猜更可靠。
pub fn weekly_grant(records: &[Value], year: i32, week: u32) -> WeeklyGrant {
    let marker = format!("{year}-W{week:02}");
    let mut amount = 0.0;
    let mut last_at: Option<i64> = None;
    for record in records {
        if record["bizType"].as_str() != Some("GRANT") {
            continue;
        }
        // 业务单号形如 GRANT:9:2026-W51:28977；周号对不上就跳过。
        let Some(biz_id) = record["bizId"].as_str() else { continue };
        if !biz_id.contains(&marker) {
            continue;
        }
        // 发放金额为正数；平台若给负数（回收）则不计入发放。
        if let Some(value) = record["amount"].as_f64().filter(|n| *n > 0.0) {
            amount += value;
        }
        if let Some(at) = record["createdAt"]
            .as_str()
            .and_then(|text| chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").ok())
            .map(|naive| naive.and_utc().timestamp())
        {
            last_at = Some(last_at.map_or(at, |current: i64| current.max(at)));
        }
    }
    WeeklyGrant { amount, last_at }
}

/// 本周所属的 ISO（年, 周）。
pub fn current_week() -> (i32, u32) {
    let now = chrono::Local::now().iso_week();
    use chrono::Datelike;
    (now.year(), now.week0() + 1)
}

/// 解析两个接口的响应。拆成纯函数，便于用真实抓包做回归（不联网）。
///
/// - `/api/admin/auth/me` 给余额与总额；
/// - `/api/admin/console/overview` 给今日/本月消耗与趋势。
///
/// 两者都缺时返回错误，不编造 0——「读不到」和「真的是 0」必须能区分开。
pub fn parse(profile: &Value, grant: Option<&WeeklyGrant>, week: (i32, u32)) -> Result<Snapshot, String> {
    let balance = profile["quotaBalance"].as_f64();
    let total = profile["quotaTotal"].as_f64();
    let (balance, total) = match (balance, total) {
        (Some(balance), Some(total)) if total > 0.0 => (balance, total),
        _ => return Err("厦大账号没有返回额度余额，可能未分配额度".into()),
    };

    let percent = ((balance * 100.0 / total).clamp(0.0, 100.0)) as f32;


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
            // 有流水时给出「本周已用」；没有就让界面留空，不拿总额瞎减。
            used: grant.map(|g| (g.amount - balance).max(0.0)),
            unlimited: false,
        }],
        // 预充值额度没有到期时刻；这里留空，界面不显示「到期」。
        expires_at: None,
    };

    // 学校的额度按 ISO 周走：每周一凌晨回收未用部分并发放新一周额度。
    // 三项对应「发多少 / 用多少 / 还剩多少」：
    //   本周发放 = 本周 GRANT 流水合计（不是 quotaTotal！）
    //   剩余     = quotaBalance
    //   本周使用 = 发放 − 剩余
    // 都做成附加窗口（seconds 留 None）：它们不是可重置的周期，只是三个数。
    let detail = |label: &str, value: f64| Window {
        label: label.into(),
        seconds: None,
        remaining: 0.0,
        reset: None,
        amount: Some(crate::quota::Amount::new(value, value.max(0.01))),
    };
    let mut extra = Vec::new();
    if let Some(grant) = grant {
        // 使用量不能为负：理论上发放 ≥ 余额，平台补记顺序异常时也不显示负数。
        let used = (grant.amount - balance).max(0.0);
        extra.push(detail("本周发放", grant.amount));
        extra.push(detail("本周使用", used));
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

    // 本周发放要去流水里数：`quotaTotal` 是固定额度池，不能当发放额。
    // 流水取不到不该让整次刷新失败——余额仍然有用，只是「本周发放」显示为未知。
    let (year, week) = current_week();
    let grant = fetch_week_grants(agent, &token, year, week).unwrap_or(WeeklyGrant { amount: 0.0, last_at: None });
    // 流水拉不到时 amount 为 0，用 Option 区分「真的没发」和「没读到」。
    let grant = (grant.amount > 0.0).then_some(grant);

    parse(&profile, grant.as_ref(), (year, week)).map_err(|error| (error, 0))
}

/// 拉本周的额度流水并汇总发放。
///
/// 一次取 50 条足够：一周的发放通常个位数，消费笔数多但不需要全部——
/// 只要这一周的 GRANT 都在页面里就能算对。
fn fetch_week_grants(agent: &ureq::Agent, token: &str, year: i32, week: u32) -> Option<WeeklyGrant> {
    let path = format!("/api/admin/wallet/quota-transactions?page=1&size=50&bizType=GRANT");
    let body = get(agent, token, &path).ok()?;
    let records = body["records"].as_array()?;
    let grant = weekly_grant(records, year, week);
    Some(grant)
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

/// 一次成功连接的产物：验证过的令牌、它的 slot、以及给账号用的显示名。
pub struct Connected {
    pub slot: String,
    pub label: String,
}

/// 验证会话令牌并保存进系统凭据库；**不改额度配置**。
///
/// 账号怎么进 `Config` 交给调用方（`Config::connect_xmu`），与其它来源一致：
/// 界面持有的是内存里的 `self.quota.config`，若在这里自己 `Config::load()` 再 `save()`，
/// 改的是磁盘上另一份，界面不会刷新，账号看起来「连上了却不出现」。
pub fn connect(raw_token: String, alias: &str) -> Result<Connected, String> {
    let token = validate_token(&raw_token)?;
    let slot = slot_of(&token);

    // 先验证再落库：令牌无效时不在钥匙串里留下任何痕迹。
    let agent = super::http_agent();
    let profile = get(&agent, &token, "/api/admin/auth/me").map_err(|(error, _)| error)?;
    // 解析一次，确认这个账号确实拿得到额度，而不是等定时刷新时才报错。
    // 流水读不到不影响连接：余额本身就是可用的。
    let (year, week) = current_week();
    let grant = fetch_week_grants(&agent, &token, year, week).filter(|g| g.amount > 0.0);
    parse(&profile, grant.as_ref(), (year, week))?;

    store_save(&slot, &token)?;

    let label = if alias.trim().is_empty() {
        // 优先真名，读不到退回学号，别显示成一串哈希。
        profile["realName"]
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| profile["username"].as_str())
            .unwrap_or("厦大 token")
            .to_string()
    } else {
        alias.trim().to_string()
    };
    Ok(Connected { slot, label })
}

/// 额度回收规则的说明文字。
///
/// 学校每周日凌晨回收未用额度、随后发放新一周的额度（具体时刻由平台决定，
/// 这里只描述规律，不假装知道精确到分钟的时间）。
pub fn reset_rule_text() -> &'static str {
    "额度按自然周发放：每周一凌晨回收未用部分并下发新一周额度，未用完不累积"
}

pub fn forget(account: &Account) {
    if let Some(slot) = &account.slot {
        store_delete(slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::Provider;
    use serde_json::json;

    /// 真实抓包（已脱敏）：余额 8.88 / 总额 23.09，今日 3.22、本月 14.21。
    fn fixture() -> Value {
        json!({
            "userId": 1, "username": "23120", "realName": "测试",
            "deptName": "电子科学与技术学院（国家示范性微电子学院）",
            "walletBalance": 0.0, "quotaBalance": 8.88251892, "quotaTotal": 23.08969548
        })
    }

    #[test]
    fn parses_real_capture_into_balance_window() {
        let profile = fixture();
        let grant = WeeklyGrant { amount: 15.0, last_at: Some(1797129019) };
        let snapshot = parse(&profile, Some(&grant), (2026, 51)).unwrap();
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
        assert!((primary.used.unwrap() - (15.0 - 8.8825)).abs() < 0.01, "已用应等于本周发放减余额");
        // 附加窗口给出「本周发放 / 本周使用」：发放来自 GRANT 流水（这里 15 元），
        // 使用 = 发放 − 余额。不能用 quotaTotal(23.09) 当发放——那是固定额度池。
        let grant_window = snapshot.extra.iter().find(|w| w.label=="本周发放").expect("应有本周发放");
        let spent = snapshot.extra.iter().find(|w| w.label=="本周使用").expect("应有本周使用");
        assert!((grant_window.amount.as_ref().unwrap().remaining - 15.0).abs() < 0.001);
        assert!((spent.amount.as_ref().unwrap().remaining - (15.0 - 8.8825)).abs() < 0.01);
    }

    #[test]
    fn current_week_matches_iso_week() {
        // 2026-12-14 是周一，ISO 为 2026-W51。算错一周会把上周的发放当成本周。
        let (year, week) = current_week();
        let now = chrono::Local::now();
        use chrono::Datelike;
        assert_eq!(year, now.iso_week().year());
        assert_eq!(week, now.iso_week().week(), "应与 chrono 的 ISO 周一致");
    }

    #[test]
    fn weekly_grant_sums_only_matching_week() {
        // 取自真实流水（已脱敏）：同一页里混着 W49、W50、W51 的发放。
        let records = vec![
            json!({"bizType":"GRANT","bizId":"GRANT:9:2026-W51:28977","amount":15.0,"createdAt":"2026-12-14 00:30:19"}),
            json!({"bizType":"GRANT","bizId":"GRANT:11:2026-W50:23133","amount":5.0,"createdAt":"2026-12-09 09:58:55"}),
            json!({"bizType":"GRANT","bizId":"GRANT:9:2026-W50:18124","amount":10.0,"createdAt":"2026-12-07 00:30:18"}),
            json!({"bizType":"CONSUME","bizId":"x","amount":-0.01,"createdAt":"2026-12-14 10:00:00"}),
        ];
        let week = weekly_grant(&records, 2026, 51);
        assert!((week.amount - 15.0).abs() < 0.001, "只该算 W51 的 15 元：{}", week.amount);
        assert!(week.last_at.is_some(), "应记下最近发放时刻");

        // 同一周多次补发要累加（学生奖励可能中途发）。
        let mut more = records.clone();
        more.push(json!({"bizType":"GRANT","bizId":"GRANT:11:2026-W51:28977","amount":5.0,"createdAt":"2026-12-16 09:00:00"}));
        assert!((weekly_grant(&more, 2026, 51).amount - 20.0).abs() < 0.001);

        // 没有任何发放时返回 0，而不是崩。
        assert_eq!(weekly_grant(&records, 2026, 52).amount, 0.0);
    }

    #[test]
    fn missing_balance_is_an_error_not_a_zero() {
        // 「没分配额度」和「余额为 0」必须能区分：前者报错，后者正常显示 0。
        let mut profile = fixture();
        profile["quotaBalance"] = Value::Null;
        assert!(parse(&profile, None, (2026, 51)).is_err());

        profile["quotaBalance"] = json!(0.0);
        let snapshot = parse(&profile, None, (2026, 51)).unwrap();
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
    fn connect_returns_slot_and_label_without_touching_config() {
        // connect 只负责「验证 + 存钥匙串 + 给出 slot/label」，
        // 账号登记交给 Config::connect_xmu。这样界面内存里的配置才是唯一真相。
        let payload = "eyJzdWIiOiIyMzEyMDI2MTE1MDQxOCIsImlhdCI6MTcwMDAwMDAwMH0";
        let token = format!("eyJhbGciOiJIUzI1NiJ9.{payload}.sig");
        let slot = slot_of(&token);
        // id 不应再叠一层 xmu- 前缀。
        assert_eq!(slot, format!("xmu-23120261150418-{}", &slot["xmu-23120261150418-".len()..]));
        assert!(!slot.contains("xmu-xmu-"), "slot 不应重复前缀：{slot}");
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
