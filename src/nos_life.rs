//! NOS 生活数据：事项 / 待办 / 宠物 / 资产的只读快照。
//!
//! 课表走 `nos.rs` 的 `/api/daozai/agenda`；事项、待办、宠物、资产则复用 NOS
//! 已有的 `/api/daozai/*` PAT 通道（与手机端同一份接口），岛仔只做展示：
//!
//! - `GET /api/daozai/todos`：全部待办（含无截止时间、已完成），进待办页；
//! - `GET /api/daozai/matters`：全部事项（长期推进，默认不设截止时间），
//!   与待办混排展示，但不写回本机 `todo.txt`；
//! - `GET /api/daozai/pets`：宠物档案 / 健康记录 / 相册 / 护理规则；
//! - `GET /api/daozai/asset`：净资产汇总 / 账户 / 资产卡片 / 维护规则。
//!
//! 这些接口用同一枚 Bearer 令牌（需 `sync:read` 或 `agenda:read` scope）。
//! 拉取失败时保留上次快照，缓存落盘 `%APPDATA%/Daozai/nos-life.json`，
//! 与课表一样显式写盘 —— 托盘退出走 `ExitProcess`，后台线程不会走 `Drop`。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 一次生活数据拉取的超时；比课表略宽，资产分析要回放一年流水。
const TIMEOUT_SECS: u64 = 15;
/// 单次响应上限，防止异常服务端把岛仔内存吃满。
const MAX_BODY: usize = 8 * 1024 * 1024;

// ---------------------------------------------------------------- 数据模型

/// NOS 待办：记录型，跨天，由 NOS 负责完成状态。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub due_at: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub matter_id: String,
    #[serde(default)]
    pub matter_title: String,
    #[serde(default)]
    pub course_id: String,
    #[serde(default)]
    pub course_name: String,
    #[serde(default)]
    pub course_color: String,
}

impl Todo {
    /// 是否已完成（NOS 的 finished 之外的值都按未完成处理）。
    pub fn done(&self) -> bool {
        self.status == "finished"
    }

    /// 待办页显示的截止时间：`YYYY-MM-DD HH:MM`，没有截止时返回空串。
    pub fn due_label(&self) -> String {
        let raw = self.due_at.trim();
        if raw.is_empty() {
            return String::new();
        }
        let day = raw.get(..10).unwrap_or(raw).to_string();
        match raw.get(11..16) {
            Some(clock) if !clock.is_empty() => format!("{day} {clock}"),
            _ => format!("{day} 23:59"),
        }
    }
}

/// NOS 事项：长期推进的事情，只有 `due_date` 这一个日期锚点。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Matter {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub progress_note: String,
    #[serde(default)]
    pub due_date: String,
    #[serde(default)]
    pub course_name: String,
    #[serde(default)]
    pub progress_count: i64,
}

impl Matter {
    pub fn done(&self) -> bool {
        self.status == "finished"
    }

    /// 事项的最近进展：优先推进记录备注，其次说明。
    pub fn detail(&self) -> &str {
        let note = self.progress_note.trim();
        if !note.is_empty() {
            return note;
        }
        self.description.trim()
    }
}

/// 宠物 / 资产的周期维护规则（疫苗、驱虫、充气等）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CareTask {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub source_type: String,
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub next_due_date: String,
    #[serde(default)]
    pub pending_count: i64,
    #[serde(default)]
    pub overdue_count: i64,
    #[serde(default)]
    pub enabled: bool,
}

impl CareTask {
    pub fn subject(&self) -> &str {
        if self.source_name.trim().is_empty() {
            "未关联"
        } else {
            self.source_name.trim()
        }
    }
}

/// 宠物档案（岛仔只展示概要，不加载头像文件）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pet {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub species: String,
    #[serde(default)]
    pub breed_detail: String,
    #[serde(default)]
    pub birthday: String,
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub remarks: String,
    #[serde(default)]
    pub latest_weight: f64,
    #[serde(default)]
    pub health_count: i64,
    #[serde(default)]
    pub image_count: i64,
    #[serde(default)]
    pub alerts: Vec<String>,
}

impl Pet {
    /// 物种中文名。
    pub fn kind_label(&self) -> &'static str {
        match self.species.trim() {
            "cat" => "猫",
            "dog" => "犬",
            "other" => "其它",
            _ => "宠物",
        }
    }

    /// 一行摘要：品种 / 标签 / 备注，取最先有内容的那个。
    pub fn summary(&self) -> &str {
        for text in [self.breed_detail.trim(), self.tags.trim(), self.remarks.trim()] {
            if !text.is_empty() {
                return text;
            }
        }
        ""
    }
}

/// 宠物接口的整体快照。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PetData {
    #[serde(default)]
    pub pets: Vec<Pet>,
    #[serde(default)]
    pub care_tasks: Vec<CareTask>,
    #[serde(default)]
    pub stats: PetStats,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PetStats {
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub normal: i64,
    #[serde(default)]
    pub alert: i64,
    #[serde(default)]
    pub health_records: i64,
    #[serde(default)]
    pub images: i64,
}

/// 资产汇总（由 NOS 按同一口径计算，岛仔不自己算）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetSummary {
    #[serde(default)]
    pub total_assets: f64,
    #[serde(default)]
    pub total_liabilities: f64,
    #[serde(default)]
    pub net_worth: f64,
    #[serde(default)]
    pub liquid_net: f64,
    #[serde(default)]
    pub account_assets: f64,
    #[serde(default)]
    pub card_value: f64,
    #[serde(default)]
    pub liability_rate: f64,
    #[serde(default)]
    pub asset_count: i64,
    #[serde(default)]
    pub liability_count: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetAccount {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub group_type: String,
    #[serde(default)]
    pub effective_balance: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetCard {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub main_category: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub net_value: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub amount: f64,
    #[serde(default)]
    pub note: String,
}

/// 资产接口的整体快照。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetData {
    #[serde(default)]
    pub summary: AssetSummary,
    #[serde(default)]
    pub accounts: Vec<AssetAccount>,
    #[serde(default)]
    pub cards: Vec<AssetCard>,
    #[serde(default)]
    pub records: Vec<AssetRecord>,
    #[serde(default)]
    pub care_tasks: Vec<CareTask>,
}

/// 一次拉取汇总：四个接口任一失败就整次失败，保留上次快照。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Life {
    #[serde(default)]
    pub todos: Vec<Todo>,
    #[serde(default)]
    pub matters: Vec<Matter>,
    #[serde(default)]
    pub pets: PetData,
    #[serde(default)]
    pub assets: AssetData,
    /// 取得这份数据的 Unix 秒。
    #[serde(default)]
    pub at: i64,
}

impl Life {
    /// 待办 + 事项的总条数（岛内列表用）。
    pub fn inbox_count(&self) -> usize {
        self.todos.len() + self.matters.len()
    }

    /// 缓存路径。
    pub fn cache_path() -> PathBuf {
        crate::model::config_dir().join("nos-life.json")
    }

    /// 载入上次成功拉取的快照。
    pub fn load() -> Option<Self> {
        std::fs::read(Self::cache_path())
            .ok()
            .and_then(|raw| serde_json::from_slice::<Life>(&raw).ok())
    }

    /// 显式落盘：托盘退出是 `ExitProcess`，不能依赖 `Drop`。
    pub fn persist(&self) {
        if let Ok(raw) = serde_json::to_vec(self) {
            let _ = crate::model::atomic_write(&Self::cache_path(), &raw);
        }
    }
}

// ---------------------------------------------------------------- 解析

fn field_str(item: &Value, key: &str) -> String {
    item.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn field_i64(item: &Value, key: &str) -> i64 {
    item.get(key).and_then(Value::as_i64).unwrap_or_default()
}

fn field_f64(item: &Value, key: &str) -> f64 {
    item.get(key).and_then(Value::as_f64).unwrap_or_default()
}

/// 宽容解析：某一条脏数据只跳过自己，不让整份快照作废。
pub fn parse(todos: &str, matters: &str, pets: &str, assets: &str, at: i64) -> Result<Life, String> {
    let todo_value: Value = serde_json::from_str(todos).map_err(|_| "待办响应格式无效".to_string())?;
    let matter_value: Value = serde_json::from_str(matters).map_err(|_| "事项响应格式无效".to_string())?;
    let pet_value: Value = serde_json::from_str(pets).map_err(|_| "宠物响应格式无效".to_string())?;
    let asset_value: Value = serde_json::from_str(assets).map_err(|_| "资产响应格式无效".to_string())?;

    let mut life = Life { at, ..Default::default() };
    for item in todo_value.as_array().into_iter().flatten() {
        let title = field_str(item, "title");
        if title.is_empty() {
            continue;
        }
        life.todos.push(Todo {
            id: field_str(item, "id"),
            title,
            description: field_str(item, "description"),
            due_at: field_str(item, "due_at"),
            status: field_str(item, "status"),
            matter_id: field_str(item, "matter_id"),
            matter_title: field_str(item, "matter_title"),
            course_id: field_str(item, "course_id"),
            course_name: field_str(item, "course_name"),
            course_color: field_str(item, "course_color"),
        });
    }
    for item in matter_value.as_array().into_iter().flatten() {
        let title = field_str(item, "title");
        if title.is_empty() {
            continue;
        }
        life.matters.push(Matter {
            id: field_str(item, "id"),
            title,
            description: field_str(item, "description"),
            status: field_str(item, "status"),
            progress_note: field_str(item, "progress_note"),
            due_date: field_str(item, "due_date"),
            course_name: field_str(item, "course_name"),
            progress_count: field_i64(item, "progress_count"),
        });
    }
    for item in pet_value["pets"].as_array().into_iter().flatten() {
        let name = field_str(item, "name");
        if name.is_empty() {
            continue;
        }
        life.pets.pets.push(Pet {
            id: field_str(item, "id"),
            name,
            species: field_str(item, "species"),
            breed_detail: field_str(item, "breed_detail"),
            birthday: field_str(item, "birthday"),
            tags: field_str(item, "tags"),
            remarks: field_str(item, "remarks"),
            latest_weight: field_f64(item, "latest_weight"),
            health_count: field_i64(item, "health_count"),
            image_count: field_i64(item, "image_count"),
            alerts: item["alerts"].as_array().map(|values| {
                values.iter().filter_map(Value::as_str).map(str::to_string).collect()
            }).unwrap_or_default(),
        });
    }
    for item in pet_value["care_tasks"].as_array().into_iter().flatten() {
        let title = field_str(item, "title");
        if title.is_empty() {
            continue;
        }
        life.pets.care_tasks.push(CareTask {
            id: field_str(item, "id"),
            title,
            source_type: field_str(item, "source_type"),
            source_id: field_str(item, "source_id"),
            source_name: field_str(item, "source_name"),
            next_due_date: field_str(item, "next_due_date"),
            pending_count: field_i64(item, "pending_count"),
            overdue_count: field_i64(item, "overdue_count"),
            enabled: item["enabled"].as_bool().unwrap_or(true),
        });
    }
    let stats = &pet_value["stats"];
    life.pets.stats = PetStats {
        total: stats["total"].as_i64().unwrap_or(life.pets.pets.len() as i64),
        normal: stats["normal"].as_i64().unwrap_or_default(),
        alert: stats["alert"].as_i64().unwrap_or_default(),
        health_records: stats["health_records"].as_i64().unwrap_or_default(),
        images: stats["images"].as_i64().unwrap_or_default(),
    };

    let summary = &asset_value["summary"];
    life.assets.summary = AssetSummary {
        total_assets: summary["total_assets"].as_f64().unwrap_or_default(),
        total_liabilities: summary["total_liabilities"].as_f64().unwrap_or_default(),
        net_worth: summary["net_worth"].as_f64().unwrap_or_default(),
        liquid_net: summary["liquid_net"].as_f64().unwrap_or_default(),
        account_assets: summary["account_assets"].as_f64().unwrap_or_default(),
        card_value: summary["card_value"].as_f64().unwrap_or_default(),
        liability_rate: summary["liability_rate"].as_f64().unwrap_or_default(),
        asset_count: summary["asset_count"].as_i64().unwrap_or_default(),
        liability_count: summary["liability_count"].as_i64().unwrap_or_default(),
    };
    for item in asset_value["accounts"].as_array().into_iter().flatten() {
        let name = field_str(item, "name");
        if name.is_empty() {
            continue;
        }
        life.assets.accounts.push(AssetAccount {
            name,
            group_type: field_str(item, "group_type"),
            effective_balance: field_f64(item, "effective_balance"),
        });
    }
    for item in asset_value["cards"].as_array().into_iter().flatten() {
        let name = field_str(item, "name");
        if name.is_empty() {
            continue;
        }
        life.assets.cards.push(AssetCard {
            name,
            main_category: field_str(item, "main_category"),
            status: field_str(item, "status"),
            net_value: field_f64(item, "net_value"),
        });
    }
    for item in asset_value["records"].as_array().into_iter().flatten() {
        let id = field_str(item, "id");
        if id.is_empty() {
            continue;
        }
        life.assets.records.push(AssetRecord {
            id,
            date: field_str(item, "date"),
            category: field_str(item, "category"),
            amount: field_f64(item, "amount"),
            note: field_str(item, "note"),
        });
    }
    for item in asset_value["care_tasks"].as_array().into_iter().flatten() {
        let title = field_str(item, "title");
        if title.is_empty() {
            continue;
        }
        life.assets.care_tasks.push(CareTask {
            id: field_str(item, "id"),
            title,
            source_type: field_str(item, "source_type"),
            source_id: field_str(item, "source_id"),
            source_name: field_str(item, "source_name"),
            next_due_date: field_str(item, "next_due_date"),
            pending_count: field_i64(item, "pending_count"),
            overdue_count: field_i64(item, "overdue_count"),
            enabled: item["enabled"].as_bool().unwrap_or(true),
        });
    }
    Ok(life)
}

// ---------------------------------------------------------------- 拉取

fn error_text(error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(401, _) => "令牌无效，请在设置里重新填写".to_string(),
        ureq::Error::Status(403, _) => "令牌缺少事项 / 宠物 / 资产的读取权限".to_string(),
        ureq::Error::Status(404, _) => "服务器版本较旧，没有生活数据接口".to_string(),
        ureq::Error::Status(code, _) => format!("生活数据服务返回 {code}"),
        _ => "生活数据网络不可用".to_string(),
    }
}

fn get_text(agent: &ureq::Agent, url: &str, token: &str, label: &str) -> Result<String, String> {
    let response = agent
        .get(url)
        .set("Accept", "application/json")
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .call()
        .map_err(error_text)?;
    let mut body = String::new();
    response.into_reader().take(MAX_BODY as u64).read_to_string(&mut body)
        .map_err(|error| format!("读取{label}失败：{error}"))?;
    Ok(body)
}

/// 构造一个生活数据接口的 URL（站点根地址 + 固定路径）。
pub fn endpoint(base: &str, path: &str) -> Result<String, String> {
    let url = url::Url::parse(base.trim())
        .map_err(|_| "生活数据服务器地址无效".to_string())?
        .join(path.trim_start_matches('/'))
        .map_err(|_| "生活数据服务器地址无效".to_string())?;
    Ok(url.to_string())
}

/// 拉一次全部生活数据。令牌与课表共用同一枚 PAT。
pub fn fetch_all(agent: &ureq::Agent, base: &str, token: &str) -> Result<Life, String> {
    if token.trim().is_empty() {
        return Err("没有配置 NOS 令牌".to_string());
    }
    let todos_url = endpoint(base, "/api/daozai/todos")?;
    let matters_url = endpoint(base, "/api/daozai/matters")?;
    let pets_url = endpoint(base, "/api/daozai/pets")?;
    let asset_url = endpoint(base, "/api/daozai/asset?months=6")?;
    let todos = get_text(agent, &todos_url, token, "待办")?;
    let matters = get_text(agent, &matters_url, token, "事项")?;
    let pets = get_text(agent, &pets_url, token, "宠物")?;
    let assets = get_text(agent, &asset_url, token, "资产")?;
    parse(&todos, &matters, &pets, &assets, chrono::Local::now().timestamp())
}

/// 与课表共用的 HTTP 客户端；单独超时，资产分析不许拖住岛体主线程。
pub fn http_agent() -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new().timeout(Duration::from_secs(TIMEOUT_SECS));
    let proxy = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "HTTP_PROXY", "http_proxy"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
        .or_else(crate::quota::system_proxy);
    if let Some(proxy) = proxy.and_then(|value| ureq::Proxy::new(value).ok()) {
        builder = builder.proxy(proxy);
    }
    builder.build()
}

/// 只用来控制后台等待节奏的小工具，便于单测不依赖真实时钟。
pub fn wait_tick(deadline: &Instant, stop: &std::sync::atomic::AtomicBool) -> bool {
    while Instant::now() < *deadline {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

// ---------------------------------------------------------------- 编辑（sync:write）

/// 事项编辑草稿。NOS 的事项是记录型，岛仔只在用户点保存时才写入。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatterDraft {
    pub id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub due_date: String,
    pub progress_note: String,
    /// 非空时保存后追加一条推进记录。
    pub progress_text: String,
}

impl MatterDraft {
    pub fn from_matter(matter: &Matter) -> Self {
        Self {
            id: matter.id.clone(),
            title: matter.title.clone(),
            description: matter.description.clone(),
            status: matter.status.clone(),
            due_date: matter.due_date.clone(),
            progress_note: matter.progress_note.clone(),
            progress_text: String::new(),
        }
    }

    pub fn payload(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "title": self.title,
            "description": self.description,
            "status": if self.status.is_empty() { "pending" } else { &self.status },
            "due_date": self.due_date,
            "progress_note": self.progress_note,
        })
    }
}

/// 宠物编辑草稿：只暴露常用字段，其余在 NOS 里保留原值。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PetDraft {
    pub id: String,
    pub name: String,
    pub species: String,
    pub breed_detail: String,
    pub birthday: String,
    pub tags: String,
    pub remarks: String,
}

impl PetDraft {
    pub fn from_pet(pet: &Pet) -> Self {
        Self {
            id: pet.id.clone(), name: pet.name.clone(), species: pet.species.clone(),
            breed_detail: pet.breed_detail.clone(), birthday: pet.birthday.clone(),
            tags: pet.tags.clone(), remarks: pet.remarks.clone(),
        }
    }

    pub fn payload(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "name": self.name,
            "species": if self.species.is_empty() { "cat" } else { &self.species },
            "breed_detail": self.breed_detail, "birthday": self.birthday,
            "tags": self.tags, "remarks": self.remarks,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HealthDraft {
    pub id: String,
    pub pet_id: String,
    pub category: String,
    pub name: String,
    pub date: String,
}

impl HealthDraft {
    pub fn payload(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "pet_id": self.pet_id,
            "category": if self.category.is_empty() { "vaccine" } else { &self.category },
            "name": self.name, "date": self.date,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountDraft {
    pub id: String,
    pub name: String,
    pub group_type: String,
    pub balance: f64,
    pub note: String,
}

impl AccountDraft {
    pub fn payload(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "name": self.name,
            "group_type": if self.group_type.is_empty() { "fund" } else { &self.group_type },
            "balance": self.balance, "note": self.note,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardDraft {
    pub id: String,
    pub name: String,
    pub main_category: String,
    pub subcategory: String,
    pub purchase_date: String,
    pub purchase_price: f64,
    pub note: String,
}

impl CardDraft {
    pub fn payload(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "name": self.name,
            "main_category": if self.main_category.is_empty() { "fixed" } else { &self.main_category },
            "subcategory": self.subcategory, "purchase_date": self.purchase_date,
            "purchase_price": self.purchase_price, "note": self.note,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordDraft {
    pub id: String,
    pub date: String,
    pub category: String,
    pub amount: f64,
    pub account_id: String,
    pub note: String,
}

impl RecordDraft {
    pub fn payload(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "date": self.date, "type": "expense",
            "category": self.category, "amount": self.amount,
            "account_id": self.account_id, "note": self.note,
        })
    }
}

/// 一条写操作。UI 只负责造请求，实际 HTTP 在后台线程执行。
#[derive(Clone, Debug, PartialEq)]
pub enum Write {
    SaveMatter(MatterDraft),
    DeleteMatter(String),
    SavePet(PetDraft),
    SaveHealth(HealthDraft),
    SaveAccount(AccountDraft),
    SaveCard(CardDraft),
    SaveRecord(RecordDraft),
    DeleteRecord(String),
}

impl Write {
    /// 给用户的完成提示。
    pub fn label(&self) -> &'static str {
        match self {
            Write::SaveMatter(_) => "事项已保存",
            Write::DeleteMatter(_) => "事项已删除",
            Write::SavePet(_) => "宠物档案已保存",
            Write::SaveHealth(_) => "健康记录已保存",
            Write::SaveAccount(_) => "资产账户已保存",
            Write::SaveCard(_) => "资产卡片已保存",
            Write::SaveRecord(_) => "收支流水已保存",
            Write::DeleteRecord(_) => "流水已删除",
        }
    }
}

fn write_json(agent: &ureq::Agent, url: &str, token: &str, body: &serde_json::Value) -> Result<(), String> {
    let response = agent
        .post(url)
        .set("Accept", "application/json")
        .set("Content-Type", "application/json")
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .send_string(&body.to_string())
        .map_err(error_text)?;
    if response.status() >= 400 {
        return Err(format!("保存失败：服务返回 {}", response.status()));
    }
    Ok(())
}

fn delete_url(agent: &ureq::Agent, url: &str, token: &str) -> Result<(), String> {
    let response = agent
        .delete(url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .call()
        .map_err(error_text)?;
    if response.status() >= 400 {
        return Err(format!("删除失败：服务返回 {}", response.status()));
    }
    Ok(())
}

/// 执行一条写操作。所有接口都用同一枚 PAT，失败原因直接给用户看。
pub fn apply(agent: &ureq::Agent, base: &str, token: &str, write: &Write) -> Result<String, String> {
    if token.trim().is_empty() {
        return Err("没有配置 NOS 令牌".to_string());
    }
    match write {
        Write::SaveMatter(draft) => {
            if draft.title.trim().is_empty() {
                return Err("事项标题不能为空".to_string());
            }
            write_json(agent, &endpoint(base, "/api/daozai/matters")?, token, &draft.payload())?;
            if !draft.progress_text.trim().is_empty() {
                let url = endpoint(base, "/api/daozai/matters/")?;
                let url = format!("{url}{}/progress", draft.id.trim());
                write_json(agent, &url, token, &serde_json::json!({"note": draft.progress_text.trim()}))?;
            }
        }
        Write::DeleteMatter(id) => {
            let url = endpoint(base, "/api/daozai/matters/")?;
            delete_url(agent, &format!("{url}{id}"), token)?;
        }
        Write::SavePet(draft) => {
            if draft.name.trim().is_empty() {
                return Err("宠物名字不能为空".to_string());
            }
            write_json(agent, &endpoint(base, "/api/daozai/pets")?, token, &draft.payload())?;
        }
        Write::SaveHealth(draft) => {
            if draft.pet_id.trim().is_empty() {
                return Err("请先选择宠物".to_string());
            }
            write_json(agent, &endpoint(base, "/api/daozai/pets/health")?, token, &draft.payload())?;
        }
        Write::SaveAccount(draft) => {
            if draft.name.trim().is_empty() {
                return Err("账户名称不能为空".to_string());
            }
            write_json(agent, &endpoint(base, "/api/daozai/asset/accounts")?, token, &draft.payload())?;
        }
        Write::SaveCard(draft) => {
            if draft.name.trim().is_empty() {
                return Err("资产卡片名称不能为空".to_string());
            }
            write_json(agent, &endpoint(base, "/api/daozai/asset/cards")?, token, &draft.payload())?;
        }
        Write::SaveRecord(draft) => {
            if draft.amount <= 0.0 {
                return Err("流水金额必须大于 0".to_string());
            }
            write_json(agent, &endpoint(base, "/api/daozai/asset/records")?, token, &draft.payload())?;
        }
        Write::DeleteRecord(id) => {
            let url = endpoint(base, "/api/daozai/asset/records/")?;
            delete_url(agent, &format!("{url}{id}"), token)?;
        }
    }
    Ok(write.label().to_string())
}

// ---------------------------------------------------------------- 测试

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> (&'static str, &'static str, &'static str, &'static str) {
        (
            r#"[{"id":"t1","title":"交实验报告","due_at":"2026-12-08T18:30","status":"pending"},{"id":"t2","title":"无期限的事","due_at":"","status":"finished"}]"#,
            r#"[{"id":"m1","title":"毕业论文","status":"pending","due_date":"2026-12-20","progress_note":"已定题","progress_count":2,"course_name":"科研训练"}]"#,
            r#"{"pets":[{"id":"p1","name":"煤球","species":"cat","latest_weight":4.2,"health_count":3,"alerts":["疫苗将至"]}],"care_tasks":[{"id":"c1","title":"疫苗接种","source_type":"pet","source_name":"煤球","next_due_date":"2026-12-15","enabled":true}],"stats":{"total":1,"normal":0,"alert":1,"health_records":3,"images":5}}"#,
            r#"{"summary":{"total_assets":12345.6,"total_liabilities":2345.6,"net_worth":10000.0,"liquid_net":8000.0,"asset_count":3,"liability_count":1,"liability_rate":0.19},"accounts":[{"name":"微信","group_type":"recharge","effective_balance":1200.5}],"cards":[{"name":"MacBook","main_category":"fixed","status":"in_use","net_value":6000.0}],"care_tasks":[{"id":"c2","title":"电瓶充气","source_type":"asset","source_name":"小电驴","next_due_date":"2026-12-10","enabled":true}]}"#,
        )
    }

    #[test]
    fn parse_keeps_todos_matters_pets_and_assets() {
        let (t, m, p, a) = samples();
        let life = parse(t, m, p, a, 1700).unwrap();
        assert_eq!(life.todos.len(), 2);
        assert_eq!(life.todos[0].due_label(), "2026-12-08 18:30");
        assert!(life.todos[1].done());
        assert_eq!(life.todos[1].due_label(), "");
        assert_eq!(life.matters.len(), 1);
        assert_eq!(life.matters[0].detail(), "已定题");
        assert_eq!(life.pets.pets[0].kind_label(), "猫");
        assert_eq!(life.pets.care_tasks[0].subject(), "煤球");
        assert_eq!(life.assets.summary.net_worth, 10000.0);
        assert_eq!(life.assets.accounts[0].effective_balance, 1200.5);
        assert_eq!(life.assets.cards[0].net_value, 6000.0);
        assert_eq!(life.assets.care_tasks[0].subject(), "小电驴");
        assert_eq!(life.inbox_count(), 3);
    }

    #[test]
    fn parse_skips_bad_items_without_losing_the_rest() {
        let (t, m, p, a) = samples();
        let inner = &t[1..t.len() - 1];
        let broken_todos = format!(r#"[{{"id":"bad"}},{}]"#, inner);
        let life = parse(&broken_todos, m, p, a, 0).unwrap();
        assert_eq!(life.todos.len(), 2, "缺 title 的行应跳过，其余保留");
    }

    #[test]
    fn write_payloads_carry_the_fields_nos_needs() {
        let matter = MatterDraft {
            id: "m1".into(), title: "毕业论文".into(), description: "写论文".into(),
            status: "pending".into(), due_date: "2026-12-20".into(),
            progress_note: "已定题".into(), progress_text: "找导师".into(),
        };
        let payload = matter.payload();
        assert_eq!(payload["title"], "毕业论文");
        assert_eq!(payload["due_date"], "2026-12-20");
        assert_eq!(payload["status"], "pending");

        let pet = PetDraft { id: "p1".into(), name: "煤球".into(), species: "cat".into(), ..Default::default() };
        assert_eq!(pet.payload()["name"], "煤球");
        let account = AccountDraft { name: "微信".into(), group_type: "recharge".into(), balance: 12.5, ..Default::default() };
        assert_eq!(account.payload()["balance"], 12.5);
        let card = CardDraft { name: "MacBook".into(), purchase_price: 8000.0, ..Default::default() };
        assert_eq!(card.payload()["main_category"], "fixed");
        let record = RecordDraft { date: "2026-12-08".into(), amount: 25.0, ..Default::default() };
        assert_eq!(record.payload()["type"], "expense");
        assert_eq!(Write::SaveMatter(matter).label(), "事项已保存");
    }

    #[test]
    fn endpoint_joins_fixed_paths_on_site_root() {
        assert_eq!(
            endpoint("http://127.0.0.1:8000/", "/api/daozai/todos").unwrap(),
            "http://127.0.0.1:8000/api/daozai/todos"
        );
        assert!(endpoint("not a url", "/api/daozai/todos").is_err());
    }
}
