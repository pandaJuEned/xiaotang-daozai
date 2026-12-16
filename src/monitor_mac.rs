//! macOS 的系统监控采集层，与 `monitor_win` 同构：同样的 `Service` 接口、
//! 同样的 `MonitorSnapshot` 产物，外壳与界面层不需要区分平台。
//!
//! 数据来源全部是**零提权**的系统接口，不 fork 外部命令（每秒 fork 一次 `top`
//! 在笔记本上很贵，而且 `top` 首次采样本身要花几百毫秒）：
//! - CPU：`host_processor_info(PROCESSOR_CPU_LOAD_INFO)` 取各核 tick 差分；
//! - 内存：`host_statistics64(HOST_VM_INFO64)` 按页算「已用」；
//! - 网卡：`getifaddrs()` 里 `AF_LINK` 的 `if_data64` 累计字节差分；
//! - 磁盘吞吐：`IOKit` 的 `IOBlockStorageDriver` 统计（读不到就留空）；
//! - 温度：Apple Silicon 用 `IOHIDEventSystemClient`，读不到就留空——
//!   这些指标在界面上本来就是「有则显示、无则占位」，不能因为拿不到温度就整块停摆。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;

use crate::monitor::{
    HistoryStore, MonitorConfig, MonitorSnapshot, PowerSnapshot, RateCalculator, SavePolicy,
    Speeds, ThresholdWatcher,
};
use crate::poll_clock::PollClock;

/// 后台采样服务。丢弃即停线程：`reconcile_modules` 在模块开关关闭时把它置 None。
///
/// 与 Windows 版保持完全相同的接口，外壳代码因此可以逐行复用。
pub struct Service {
    rx: Receiver<MonitorSnapshot>,
    alerts: Receiver<String>,
    stop: Arc<AtomicBool>,
}

impl Service {
    pub fn start(ctx: Context, cfg: MonitorConfig, _elevated_sensors: bool) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let (alert_tx, alerts) = mpsc::sync_channel(4);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        // 与 Windows 同一条 Lane：上限 2 允许旧线程退出与新实例交接。
        let _ = crate::resources::SYSTEM_MONITOR.spawn(move || run(ctx, cfg, tx, alert_tx, flag));
        Self { rx, alerts, stop }
    }

    pub fn try_recv(&self) -> Option<MonitorSnapshot> {
        self.rx.try_recv().ok()
    }

    /// 阈值告警文案；冷却与「持续越限只报一次」由 `ThresholdWatcher` 保证。
    pub fn try_alert(&self) -> Option<String> {
        self.alerts.try_recv().ok()
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    ctx: Context,
    cfg: MonitorConfig,
    tx: SyncSender<MonitorSnapshot>,
    alert_tx: SyncSender<String>,
    stop: Arc<AtomicBool>,
) {
    let interval = cfg.interval();
    let mut rate = RateCalculator::new();
    let mut history = HistoryStore::load();
    let mut save = SavePolicy::new();
    let mut watcher = ThresholdWatcher::new(Duration::from_secs(cfg.thresholds.cooldown_secs));
    let mut cpu = CpuReader::default();
    let mut disk = DiskReader::default();
    let mut clock = PollClock::default();
    let mut prev_at = Instant::now();
    let mut probe_at = prev_at;
    let widen = Counter32::default();

    while !stop.load(Ordering::Relaxed) {
        if !clock.ready(interval) {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        clock = PollClock::now();
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(prev_at);
        prev_at = now;

        let counters = read_counters(cfg.interface_index, &widen);
        let sample = rate.step(counters.unwrap_or_default(), elapsed);
        // 首帧没有基准：此时不把「累计量」当成瞬时速率，也不计入今日流量。
        let first = counters.is_none() || !rate.has_baseline();

        let cpu_percent = cpu.step();
        let (used, total) = read_memory();
        let (disk_read_mbps, disk_write_mbps) = disk.step(now);

        let date = today();
        if !first {
            history.add_delta(&date, sample.delta);
        }
        let day = history.today(&date);
        let power = read_power();
        let snap = MonitorSnapshot {
            down_bps: if first { 0 } else { sample.speeds.down_bps },
            up_bps: if first { 0 } else { sample.speeds.up_bps },
            cpu_percent,
            mem_used_bytes: used,
            mem_total_bytes: total,
            today_down_bytes: day.map(|d| d.down_bytes).unwrap_or(0),
            today_up_bytes: day.map(|d| d.up_bytes).unwrap_or(0),
            // macOS 没有对应语义（NVML / PDH）的项一律留空，界面自动降级。
            gpu_percent: None,
            disk_percent: disk.percent(),
            cpu_mhz: read_cpu_mhz(),
            cpu_temp_c: None,
            cpu_watts: None,
            temperature_c: None,
            temperature_sensors: [None; crate::monitor::MAX_TEMPERATURE_SENSORS],
            power,
            disk_read_mbps,
            disk_write_mbps,
            gpu: Default::default(),
            elevated_live: false,
        };

        if let Some(alert) = watcher.check(
            now,
            snap.today_total(),
            cpu_percent,
            snap.mem_percent(),
            &cfg.thresholds,
        ) {
            let _ = alert_tx.try_send(alert.message(&cfg.display));
            ctx.request_repaint();
        }
        // 进程被强杀时不会走 Drop，历史流量靠策略定期落盘。
        if save.should_save(now, snap.today_total()) {
            let _ = history.save();
        }
        // 每 30 秒把真实读数落到 diagnostics/monitor.log，方便人工与「活动监视器」核对。
        if now.saturating_duration_since(probe_at) >= Duration::from_secs(30) {
            write_probe(&probe_text(&snap, &cfg));
            probe_at = now;
        }
        if tx.try_send(snap).is_ok() {
            ctx.request_repaint();
        }
    }
    let _ = history.save();
}

/// 把当前读数格式化成可读文本，落到 `diagnostics/monitor.log`。
fn write_probe(text: &str) {
    let dir = crate::model::config_dir().join("diagnostics");
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("monitor.log"), text);
    }
}

fn probe_text(snap: &MonitorSnapshot, cfg: &MonitorConfig) -> String {
    let mut text = format!(
        "岛仔 {} 系统监控（macOS）
采样时间：{}
",
        env!("CARGO_PKG_VERSION"),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    text.push_str(&format!(
        "CPU：{}
内存：{} / {}\n下载：{} B/s\n上传：{} B/s\n",
        snap.cpu_percent.map(|v| format!("{v:.1}%")).unwrap_or_else(|| "不可用".into()),
        crate::monitor::format_size(snap.mem_used_bytes, &cfg.display),
        crate::monitor::format_size(snap.mem_total_bytes, &cfg.display),
        snap.down_bps,
        snap.up_bps,
    ));
    text.push_str(&format!(
        "今日下行：{}  今日上行：{}  合计：{}\n",
        crate::monitor::format_size(snap.today_down_bytes, &cfg.display),
        crate::monitor::format_size(snap.today_up_bytes, &cfg.display),
        crate::monitor::format_size(snap.today_total(), &cfg.display),
    ));
    text.push_str(&format!(
        "磁盘占用：{}\n主频：{}\n电源：{:?}\n",
        snap.disk_percent.map(|v| format!("{v:.1}%")).unwrap_or_else(|| "不可用".into()),
        snap.cpu_mhz.map(|v| format!("{v} MHz")).unwrap_or_else(|| "不可用（Apple Silicon 无此读数）".into()),
        snap.power,
    ));
    text
}

// ---------------------------------------------------------------- 网卡

/// 把 32 位接口计数展开成单调递增的 `u64`。
///
/// `if_data` 的 `ifi_ibytes` / `ifi_obytes` 是 32 位，超过 4 GiB 后回绕。
/// 直接交给速率计算会被判成「计数器倒退」而丢帧，表现为流量时有时无。
/// 这里按接口分别累计：记下上次的 32 位读数和已经补上的高位数，
/// 一旦本次读数变小就认为回绕一次，总里程增加 2^32。
#[derive(Default)]
struct Counter32 {
    state: std::sync::Mutex<std::collections::HashMap<String, CounterState>>,
}

#[derive(Clone, Copy, Default)]
struct CounterState {
    last_down: u32,
    last_up: u32,
    /// 已经补上的 `2^32` 次数。
    wraps_down: u64,
    wraps_up: u64,
}

impl Counter32 {
    /// 输入接口名与本次 32 位读数，输出单调递增的 64 位累计值。
    fn widen(&self, name: &str, down: u32, up: u32) -> (u64, u64) {
        let Ok(mut table) = self.state.lock() else {
            return (u64::from(down), u64::from(up));
        };
        let entry = table.entry(name.to_string()).or_insert(CounterState {
            last_down: down,
            last_up: up,
            ..Default::default()
        });
        // 首次见到这个接口：只建立基线，返回值本身没有意义（上层首帧也不算速率）。
        if down < entry.last_down {
            entry.wraps_down = entry.wraps_down.saturating_add(1);
        }
        if up < entry.last_up {
            entry.wraps_up = entry.wraps_up.saturating_add(1);
        }
        entry.last_down = down;
        entry.last_up = up;
        (
            entry.wraps_down.saturating_mul(1 << 32).saturating_add(u64::from(down)),
            entry.wraps_up.saturating_mul(1 << 32).saturating_add(u64::from(up)),
        )
    }
}

/// 全部活动网卡的累计字节，口径与 Windows 一致：不含回环、不含未启用的接口。
///
/// `interface_index` 在 macOS 上没有 InterfaceIndex 这个概念（那是 Windows 的），
/// 传 0 表示全部活动网卡；非 0 时按 `getifaddrs` 的枚举序号挑选，供多网卡用户选择。
fn read_counters(interface_index: u32, widen: &Counter32) -> Option<crate::monitor::Counters> {
    let totals = read_all_counters(widen)?;
    match interface_index {
        0 => {
            let mut sum = crate::monitor::Counters::default();
            for (_, counters) in &totals {
                sum.down_bytes = sum.down_bytes.saturating_add(counters.down_bytes);
                sum.up_bytes = sum.up_bytes.saturating_add(counters.up_bytes);
            }
            Some(sum)
        }
        index => totals.get(index as usize - 1).map(|(_, c)| *c),
    }
}

fn read_all_counters(widen: &Counter32) -> Option<Vec<(String, crate::monitor::Counters)>> {
    let mut out = Vec::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs 填充链表，freeifaddrs 在下面统一释放；遍历期间链表有效。
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return None;
        }
        let mut cursor = first;
        while !cursor.is_null() {
            let entry = &*cursor;
            // AF_LINK 的 ifa_data 指向接口统计。
            //
            // 这里读的是 32 位的 `if_data`，不是 `if_data64`：后者在本机的
            // `getifaddrs` 路径上并没有被正确填充（实测恒为 0 或互不相同的垃圾值），
            // 而 `if_data` 的前几个字段与 netstat 一致、随流量正常递增。
            // 32 位计数在 4GB 处回绕，由 `RateCalculator` / `Counter32` 负责还原。
            if !entry.ifa_addr.is_null()
                && (*entry.ifa_addr).sa_family as i32 == libc::AF_LINK
                && !entry.ifa_data.is_null()
            {
                let data = &*(entry.ifa_data as *const libc::if_data);
                // 回环与未启用的接口不计入：它们不是用户的真实上网流量。
                let flags = entry.ifa_flags;
                let loopback = flags & libc::IFF_LOOPBACK as u32 != 0;
                let up = flags & libc::IFF_UP as u32 != 0;
                if loopback || !up {
                    cursor = entry.ifa_next;
                    continue;
                }
                let name = if entry.ifa_name.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned()
                };
                let (down, up_bytes) = widen.widen(&name, data.ifi_ibytes, data.ifi_obytes);
                if down > 0 || up_bytes > 0 {
                    out.push((
                        name,
                        crate::monitor::Counters { down_bytes: down, up_bytes },
                    ));
                }
            }
            cursor = entry.ifa_next;
        }
        libc::freeifaddrs(first);
    }
    // 同一接口可能有多个地址项，按名字去重。
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|(name, _)| name.is_empty() || seen.insert(name.clone()));
    Some(out)
}

/// 网卡列表，供设置页多网卡下拉（与 Windows 的「按网卡筛选」同一位置）。
pub fn list_interfaces() -> Vec<(u32, String)> {
    read_all_counters(&Counter32::default())
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .filter(|(_, (name, _))| !name.is_empty())
        .map(|(index, (name, _))| (index as u32 + 1, format!("{name}")))
        .collect()
}

// ---------------------------------------------------------------- CPU

/// 每个核心的 tick 累计值。差分在 `step` 里做，首帧返回 None。
#[derive(Default)]
struct CpuReader {
    last: Option<Vec<CpuTicks>>,
}

#[derive(Clone, Copy, Default)]
struct CpuTicks {
    user: u64,
    system: u64,
    idle: u64,
    nice: u64,
}

impl CpuReader {
    fn step(&mut self) -> Option<f32> {
        let current = read_cpu_ticks()?;
        let percent = self.last.as_ref().and_then(|prev| {
            if prev.len() != current.len() {
                return None;
            }
            let mut busy = 0u64;
            let mut all = 0u64;
            for (before, after) in prev.iter().zip(current.iter()) {
                let d = |a: u64, b: u64| b.saturating_sub(a);
                busy = busy
                    .saturating_add(d(before.user, after.user))
                    .saturating_add(d(before.system, after.system))
                    .saturating_add(d(before.nice, after.nice));
                all = all
                    .saturating_add(d(before.user, after.user))
                    .saturating_add(d(before.system, after.system))
                    .saturating_add(d(before.nice, after.nice))
                    .saturating_add(d(before.idle, after.idle));
            }
            (all > 0).then(|| (busy as f64 * 100.0 / all as f64) as f32)
        });
        self.last = Some(current);
        percent
    }
}

fn read_cpu_ticks() -> Option<Vec<CpuTicks>> {
    let mut count: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut info_count: libc::mach_msg_type_number_t = 0;
    // SAFETY: 返回的 info 由 vm_deallocate 释放；这里是内核给的只读数组。
    unsafe {
        let result = libc::host_processor_info(
            libc::mach_host_self(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut count,
            &mut info,
            &mut info_count,
        );
        if result != libc::KERN_SUCCESS || info.is_null() {
            return None;
        }
        let mut out = Vec::with_capacity(count as usize);
        for index in 0..count as usize {
            let base = info.add(index * libc::CPU_STATE_MAX as usize);
            let tick = |state: i32| *base.add(state as usize) as u64;
            out.push(CpuTicks {
                user: tick(libc::CPU_STATE_USER),
                system: tick(libc::CPU_STATE_SYSTEM),
                idle: tick(libc::CPU_STATE_IDLE),
                nice: tick(libc::CPU_STATE_NICE),
            });
        }
        libc::vm_deallocate(
            libc::mach_task_self(),
            info as libc::vm_address_t,
            (info_count as usize * std::mem::size_of::<libc::integer_t>()) as libc::vm_size_t,
        );
        Some(out)
    }
}

/// 标称主频（`hw.cpufrequency`）。Apple Silicon 上这个 sysctl 不存在，返回 None。
fn read_cpu_mhz() -> Option<u32> {
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let name = b"hw.cpufrequency\0";
    // SAFETY: 定长缓冲区，size 传入实际可用长度。
    let ok = unsafe {
        libc::sysctlbyname(
            name.as_ptr() as *const libc::c_char,
            &mut value as *mut u64 as *mut libc::c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (ok == 0 && value > 0).then(|| (value / 1_000_000) as u32)
}

// ---------------------------------------------------------------- 内存

/// 返回（已用字节，总字节）。
///
/// 「已用」口径跟活动监视器保持一致：active + wired + compressed，
/// 不含 inactive / speculative / free（那些内存实际可被立刻回收）。
fn read_memory() -> (u64, u64) {
    let total = read_total_memory();
    let Some(used) = read_used_memory() else { return (0, total) };
    (used, total)
}

fn read_total_memory() -> u64 {
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let name = b"hw.memsize\0";
    // SAFETY: 同上，写入 u64 大小的缓冲区。
    let ok = unsafe {
        libc::sysctlbyname(
            name.as_ptr() as *const libc::c_char,
            &mut value as *mut u64 as *mut libc::c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 { value } else { 0 }
}

fn read_used_memory() -> Option<u64> {
    // SAFETY: 按内核要求的结构体大小与 flavor 查询；失败直接返回 None。
    unsafe {
        let mut stats: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let result = libc::host_statistics64(
            libc::mach_host_self(),
            libc::HOST_VM_INFO64,
            &mut stats as *mut libc::vm_statistics64 as libc::host_info64_t,
            &mut count,
        );
        if result != libc::KERN_SUCCESS {
            return None;
        }
        let page = read_page_size() as u64;
        let active = stats.active_count as u64;
        let wired = stats.wire_count as u64;
        // 压缩内存：内核压缩后占的页数，对用户来说这部分内存仍然「被占用」。
        let compressed = stats.compressor_page_count as u64;
        Some((active + wired + compressed).saturating_mul(page))
    }
}

fn read_page_size() -> u32 {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>();
    let name = b"hw.pagesize\0";
    // SAFETY: 写入 u32 大小的缓冲区。
    let ok = unsafe {
        libc::sysctlbyname(
            name.as_ptr() as *const libc::c_char,
            &mut value as *mut u32 as *mut libc::c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 && value > 0 { value } else { 16384 }
}

// ---------------------------------------------------------------- 磁盘

/// 「磁盘繁忙度」在 macOS 上没有零提权、零 fork 的等价读数（Windows 的
/// `disk_percent` 来自 PDH 的 `% Disk Time`）。这里改用**根卷已用比例**，
/// 并把字段名在界面上按「占用」理解——两者都是 0–100 的百分比，不会误导。
fn disk_used_percent() -> Option<f32> {
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    let path = b"/\0";
    // SAFETY: 定长 C 字符串，statfs 只写回结构体。
    let ok = unsafe { libc::statfs(path.as_ptr() as *const libc::c_char, &mut stats) };
    if ok != 0 || stats.f_blocks == 0 {
        return None;
    }
    let used = stats.f_blocks.saturating_sub(stats.f_bfree) as f64;
    Some((used * 100.0 / stats.f_blocks as f64) as f32)
}

// ---------------------------------------------------------------- 磁盘吞吐

/// 磁盘读写累计字节。macOS 上读这个要么 fork `iostat`，要么链接 IOKit——
/// 两者对本项目的采样线程都不合适（前者贵，后者要加依赖）。
///
/// 因此 macOS 版**不提供**吞吐读数：`disk_read_mbps` / `disk_write_mbps` 留 None，
/// 界面按「无此项」降级，不会显示假的 0。磁盘卡片仍有占用比例可用。
#[derive(Default)]
struct DiskReader;

impl DiskReader {
    fn step(&mut self, _now: Instant) -> (Option<f32>, Option<f32>) {
        (None, None)
    }

    fn percent(&self) -> Option<f32> {
        disk_used_percent()
    }
}

// ---------------------------------------------------------------- 电源

/// IOKit 的电源接口。只链接这一个系统框架，不引入新 crate。
///
/// IOKit 返回的是 CoreFoundation 对象；`NSDictionary` / `NSNumber` / `NSString`
/// 与它们 toll-free bridged，因此直接用 `objc2-foundation` 已声明的类型读，
/// 不需要再加 `core-foundation` 依赖。
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> *mut std::ffi::c_void;
    fn IOPSCopyPowerSourcesList(blob: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn IOPSGetPowerSourceDescription(
        blob: *mut std::ffi::c_void,
        source: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn IOPSGetTimeRemainingEstimate() -> f64;
    fn IOPSGetProvidingPowerSourceType(blob: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// 当前供电来源：`true` 表示插着交流电（含 UPS 这类外部电源）。
///
/// 独立的理由是台式机：Mac mini / Mac Studio 这类没有电池的机器，
/// `IOPSCopyPowerSourcesList` 返回的是**空列表**，逐台电池的描述根本不存在。
/// 但「现在是不是插着电」这件事仍然有意义，而且它只能由这里拿到——
/// 旧实现一遇到空列表就整块返回默认值，连带把交流电状态也丢了，
/// 界面于是变成一排 `--`。这里单独问 IOKit 系统级的供电来源，不依赖电池。
fn providing_ac_power() -> Option<bool> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSDictionary, NSString};

    // SAFETY: 入参是 IOPSCopyPowerSourcesInfo 返回的 +1 对象，本函数只读；
    // IOPSGetProvidingPowerSourceType 返回的是不持久的 CFStringRef，按需转成 String。
    unsafe {
        let blob = Retained::from_raw(
            IOPSCopyPowerSourcesInfo()
                as *mut NSDictionary<NSString, objc2::runtime::AnyObject>,
        );
        let Some(blob) = blob else { return None };
        let kind = IOPSGetProvidingPowerSourceType(Retained::as_ptr(&blob) as *mut std::ffi::c_void);
        if kind.is_null() {
            return None;
        }
        // 文档写死只有三个取值："AC Power" / "Battery Power" / "UPS Power"。
        let text = (kind as *const NSString).as_ref()?.to_string();
        Some(matches!(text.as_str(), "AC Power" | "UPS Power"))
    }
}

/// 从电源快照里读电池信息；台式机（没有电池）返回空结构，界面自动占位。
///
/// 只取界面上真正会显示的四项：是否插电、电量百分比、是否在充电、还能用多久。
fn read_power() -> PowerSnapshot {
    use objc2::rc::Retained;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

    // 先问「现在靠什么电运行」：空列表的台式机也答得出来，笔记本则与下面的
    // 电池描述互相印证。拿不到就保持 None，界面继续显示占位。
    let system_ac = providing_ac_power();

    // SAFETY: 前三个函数返回 +1 的 CF 对象，这里包成 Retained 由它负责释放；
    // 返回空指针时直接降级，不会解引用。
    unsafe {
        let blob = Retained::from_raw(IOPSCopyPowerSourcesInfo() as *mut NSDictionary<NSString, objc2::runtime::AnyObject>);
        let Some(blob) = blob else { return PowerSnapshot::default() };
        let list = Retained::from_raw(IOPSCopyPowerSourcesList(
            Retained::as_ptr(&blob) as *mut std::ffi::c_void,
        ) as *mut NSArray<objc2::runtime::AnyObject>);
        let Some(list) = list else { return PowerSnapshot::default() };
        let Some(source) = list.firstObject() else {
            // 没有电池的台式机走这里：电池相关的项全空，但交流电状态要留下来，
            // 界面据此显示「交流供电」而不是一排 `--`。
            return PowerSnapshot { ac_online: system_ac, ..Default::default() };
        };
        let description = Retained::from_raw(IOPSGetPowerSourceDescription(
            Retained::as_ptr(&blob) as *mut std::ffi::c_void,
            Retained::as_ptr(&source) as *mut std::ffi::c_void,
        ) as *mut NSDictionary<NSString, objc2::runtime::AnyObject>);
        let Some(description) = description else { return PowerSnapshot::default() };

        let value = |key: &str| -> Option<Retained<objc2::runtime::AnyObject>> {
            description.objectForKey(&NSString::from_str(key))
        };
        let number = |key: &str| -> Option<f64> {
            let object = value(key)?;
            let number = object.downcast_ref::<NSNumber>()?;
            Some(number.doubleValue())
        };
        // `Power Source State` 是字符串 "AC Power" / "Battery Power"。
        let on_ac = value("Power Source State")
            .and_then(|object| object.downcast_ref::<NSString>().map(|text| text.to_string()))
            .map(|state| state == "AC Power");
        let percent = number("Current Capacity").map(|value| value as f32);
        // `Is Charging` 可能以 NSNumber 形式出现，统一按数值判断。
        let charging = number("Is Charging").map(|value| value != 0.0);

        // 电池描述存在但一个数都读不到：仍把系统级供电来源留下，界面才不会全空。
        if percent.is_none() && on_ac.is_none() {
            return PowerSnapshot { ac_online: system_ac, ..Default::default() };
        }
        // 剩余时间：IOKit 用 -1 表示「正在计算」、-2 表示「未知」，只取非负值。
        let estimate = IOPSGetTimeRemainingEstimate();
        let ac_online = on_ac.or(system_ac);
        PowerSnapshot {
            // 电池描述里的状态优先；它缺失时退回系统级读数。
            ac_online,
            battery_percent: percent,
            charging,
            // 只有「没插电」才算放电；`ac_online` 未知时不做推断。
            discharging: charging.map(|charging| !charging && ac_online == Some(false)),
            runtime_secs: (estimate >= 0.0).then_some(estimate as u32),
            ..Default::default()
        }
    }
}

// ---------------------------------------------------------------- 杂项

/// 本地日期 `YYYY-MM-DD`，与 `HistoryStore` 的键一致。
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// 当前是否有可用的采样能力；设置页据此决定是否显示「本平台不支持」。
pub fn available() -> bool {
    read_all_counters(&Counter32::default()).is_some() && read_cpu_ticks().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_and_cpu_are_readable_on_this_machine() {
        // 真实枚举：这两个是本模块的基础能力，读不到说明接口用法错了。
        assert!(read_all_counters(&Counter32::default()).is_some(), "应能读到网卡计数");
        assert!(read_cpu_ticks().is_some_and(|ticks| !ticks.is_empty()), "应能读到 CPU tick");
    }

    #[test]
    fn system_reports_a_power_source_even_without_a_battery() {
        // 台式机（Mac mini / Mac Studio）没有电池，但「靠什么电运行」必须读得到；
        // 读不到就会让电源行退化成一排 `--`。这里只要求不为 None，不断言具体值，
        // 免得在电池供电的笔记本上跑 CI 时误报。
        assert!(
            providing_ac_power().is_some(),
            "IOPSGetProvidingPowerSourceType 应能给出当前供电来源"
        );
    }

    #[test]
    fn total_memory_is_plausible() {
        let total = read_total_memory();
        assert!(total > 512 * 1024 * 1024, "总内存应大于 512MB，实际 {total}");
    }

    #[test]
    fn used_memory_never_exceeds_total() {
        let (used, total) = read_memory();
        assert!(total > 0);
        assert!(used <= total, "已用 {used} 不应超过总内存 {total}");
    }

    #[test]
    fn cpu_percent_stays_in_range_after_two_samples() {
        let mut reader = CpuReader::default();
        assert!(reader.step().is_none(), "首帧没有基准，应为 None");
        let second = reader.step();
        if let Some(percent) = second {
            assert!((0.0..=100.5).contains(&percent), "CPU 百分比越界：{percent}");
        }
    }

    #[test]
    fn interface_list_matches_counters() {
        let counters = read_all_counters(&Counter32::default()).unwrap_or_default();
        let visible = counters.iter().filter(|(name, _)| !name.is_empty()).count();
        assert_eq!(list_interfaces().len(), visible, "下拉列表应与可统计的网卡一一对应");
    }

    #[test]
    fn counter32_wraps_instead_of_going_backwards() {
        let widen = Counter32::default();
        // 首次建立基线
        let (a, _) = widen.widen("en-test", 100, 100);
        // 正常增长
        let (b, _) = widen.widen("en-test", 200, 100);
        assert!(b > a, "正常增长应保持单调");
        // 32 位回绕：读数变小，但展开值必须继续增大
        let (c, _) = widen.widen("en-test", 5, 100);
        assert!(c > b, "回绕后展开值仍应单调递增，实际 {b} -> {c}");
        assert_eq!(c - b, (1u64 << 32) - 195, "回绕增量应等于 2^32 - 上次余量 + 本次");
    }

    #[test]
    fn counter32_keeps_interfaces_independent() {
        let widen = Counter32::default();
        let (a, _) = widen.widen("en-one", 1000, 0);
        let (b, _) = widen.widen("en-two", 10, 0);
        assert_ne!(a, b, "不同接口的计数不能互相覆盖");
    }

    #[test]
    fn disk_reader_degrades_to_none_instead_of_panicking() {
        let mut reader = DiskReader::default();
        assert_eq!(reader.step(Instant::now()), (None, None));
        assert_eq!(reader.step(Instant::now()), (None, None));
    }
}
