//! 复用系统监控页的 419 × 236 布局。详细读数不写入设备在场信息。
use super::{GpuPowerKind, Reading};
use crate::{
    app::{App, MONITOR_PAGE},
    extras::{setting_row, settings_card, settings_label},
    monitor::{MonitorSnapshot, Service},
    paint::{Card, H},
    theme::{self, W},
};
use eframe::egui::{self, Color32};
use std::{
    os::windows::io::OwnedHandle,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Overview,
    Cpu,
    Gpu,
    Memory,
    Disk,
    Network,
}

const TABS: [(Tab, &str, Color32); 5] = [
    (Tab::Cpu, "CPU", Color32::from_rgb(99, 218, 207)),
    (Tab::Gpu, "显卡", Color32::from_rgb(179, 160, 255)),
    (Tab::Memory, "内存", Color32::from_rgb(255, 200, 109)),
    (Tab::Disk, "磁盘", Color32::from_rgb(240, 146, 170)),
    (Tab::Network, "网络", Color32::from_rgb(110, 178, 250)),
];

#[derive(Default)]
pub(crate) struct Panel {
    tab: Tab,
    second_page: bool,
    latest: Reading,
    pause: Option<OwnedHandle>,
    starting: Option<mpsc::Receiver<Result<(), &'static str>>>,
    requested: Option<Instant>,
    error: Option<&'static str>,
}

impl App {
    pub fn receive_performance(
        &mut self,
        service: &Service,
        visible: bool,
    ) -> Option<MonitorSnapshot> {
        let detail = visible
            && self.page == MONITOR_PAGE
            && self.open
            && !self.wireless_open
            && self.performance.tab != Tab::Overview
            && !crate::system::screen_locked();
        let (snapshot, reading) = service.try_frame(detail)?;
        self.performance.latest = reading;
        Some(snapshot)
    }

    pub fn update_sensor_state(&mut self, ctx: &egui::Context, monitoring: bool) {
        let panel = &mut self.performance;
        if !monitoring || !self.open || self.page != MONITOR_PAGE || self.wireless_open {
            panel.tab = Tab::Overview;
            panel.second_page = false;
        }
        if !monitoring || !self.monitor_cfg.cpu_sensors {
            if panel.pause.is_none() && super::NATIVE_CPU_AVAILABLE {
                panel.pause = super::pause_probe();
            }
            panel.requested = None;
            if !monitoring {
                panel.latest = Reading::default();
            }
        } else {
            panel.pause = None;
        }
        if let Some(rx) = &panel.starting {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Ok(())) => panel.requested = Some(Instant::now()),
                Ok(Err(msg)) => panel.error = Some(msg),
                Err(mpsc::TryRecvError::Disconnected) => {
                    panel.error = Some("采集器启动中断，请重试")
                }
            }
            panel.starting = None;
        }
        if panel.latest.native_sensor_active {
            panel.requested = None;
            panel.error = None;
        } else if let Some(at) = panel.requested {
            if at.elapsed() > self.monitor_cfg.interval() + Duration::from_secs(12) {
                panel.requested = None;
                panel.error = Some("未收到采集器响应，请检查 PawnIO 驱动和 Windows 授权");
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    pub(crate) fn performance_settings(&mut self, ui: &mut egui::Ui) {
        settings_label(ui, "硬件传感器");
        settings_card(ui, |ui| {
            setting_row(
                ui,
                "CPU 温度与功耗",
                "优先显示 PawnIO 封装温度，也可读取已运行的 Core Temp。关闭后暂停硬件采集器。",
                &mut self.monitor_cfg.cpu_sensors,
            );
            let enabled = self.monitor_cfg.enabled && self.monitor_cfg.cpu_sensors;
            let panel = &mut self.performance;
            let active = enabled && panel.latest.native_sensor_active;
            let waiting = panel.starting.is_some() || panel.requested.is_some();
            let available = super::NATIVE_CPU_AVAILABLE && super::pawnio_installed();
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let label = if active {
                    "PawnIO 采集中"
                } else if waiting {
                    "正在启动…"
                } else {
                    "启动 PawnIO 采集"
                };
                if ui
                    .add_enabled(
                        enabled && available && !active && !waiting,
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    let (tx, rx) = mpsc::channel();
                    let ctx = ui.ctx().clone();
                    panel.error = None;
                    panel.starting = Some(rx);
                    if std::thread::Builder::new()
                        .name("daozai-cpu-probe".into())
                        .spawn(move || {
                            let _ = tx.send(super::start_cpu_probe());
                            ctx.request_repaint();
                        })
                        .is_err()
                    {
                        panel.starting = None;
                        panel.error = Some("无法创建采集任务，请稍后重试");
                    }
                }
                if enabled {
                    ui.label(format!(
                        "{}  ·  {}",
                        panel.cpu_label(),
                        watts(panel.latest.cpu_watts)
                    ));
                }
            });
            let hint = if !enabled {
                "请先开启系统监控和 CPU 温度与功耗。"
            } else if !super::NATIVE_CPU_AVAILABLE {
                "此构建未内置采集器，可通过 Core Temp 读取温度。"
            } else if !available {
                "未检测到 PawnIO 驱动。可使用 Core Temp，或安装 PawnIO 后再点启动。"
            } else if active && panel.latest.cpu_temp.is_none() {
                "采集器正在运行，硬件暂未返回可用温度。"
            } else {
                "启动时由 Windows 请求管理员授权。采集器随岛仔退出，进程排行只在本机查看。"
            };
            ui.small(hint);
            if enabled {
                if let Some(msg) = panel.error {
                    ui.colored_label(ui.visuals().error_fg_color, msg);
                }
            }
        });
    }
}

fn percent(value: Option<f32>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.0}%"))
}
fn watts(value: Option<f32>) -> String {
    value.map_or_else(|| "功耗 —".into(), |v| format!("{v:.1} W"))
}
fn bytes(v: u64) -> String {
    if v >= 1 << 30 {
        format!("{:.1} GB", v as f64 / 1073741824.)
    } else if v >= 1 << 20 {
        format!("{:.0} MB", v as f64 / 1048576.)
    } else {
        format!("{:.0} KB", v as f64 / 1024.)
    }
}
fn capacity(v: Option<(u64, u64)>) -> String {
    v.map_or_else(
        || "—".into(),
        |(used, total)| format!("{} / {}", bytes(used), bytes(total)),
    )
}

impl Panel {
    fn cpu_label(&self) -> String {
        let name = if self.latest.cpu_package_temp {
            "CPU 封装"
        } else {
            "Core Temp"
        };
        self.latest
            .cpu_temp
            .map_or_else(|| "CPU 温度 —".into(), |v| format!("{name} {v:.0}°C"))
    }

    pub(crate) fn draw(&mut self, c: &Card, snapshot: &MonitorSnapshot) -> bool {
        if self.tab == Tab::Overview {
            let enter = c
                .hit(36., 123., 76., 16., "monitor-performance")
                .on_hover_text("查看各核心、显卡引擎和程序排行");
            c.centered_text(
                38.,
                131.,
                "性能详情  ›",
                10.,
                W::Semibold,
                if enter.hovered() {
                    theme::WHITE
                } else {
                    theme::CYAN
                },
                H::Left,
            );
            if enter.clicked() {
                self.tab = Tab::Cpu;
            }
            return false;
        }
        let back = c.hit(320., 7., 58., 22., "performance-back");
        c.centered_text(
            349.,
            18.,
            "返回总览",
            10.5,
            W::Semibold,
            if back.hovered() {
                theme::WHITE
            } else {
                theme::GRAY
            },
            H::Center,
        );
        if back.clicked() {
            self.tab = Tab::Overview;
            self.second_page = false;
            return true;
        }
        let mut accent = theme::CYAN;
        for (i, (tab, label, color)) in TABS.into_iter().enumerate() {
            let x = 37. + i as f32 * 70.;
            let hit = c.hit(x, 35., 64., 22., ("performance-tab", i));
            if hit.clicked() {
                self.tab = tab;
                self.second_page = false;
            }
            let active = self.tab == tab;
            if active {
                accent = color;
            }
            let bg = if active {
                color.gamma_multiply(0.18)
            } else {
                Color32::from_white_alpha(if hit.hovered() { 26 } else { 12 })
            };
            c.fill(x, 35., 64., 22., 7., bg);
            c.centered_text(
                x + 32.,
                46.,
                label,
                11.,
                W::Semibold,
                if active { color } else { theme::WHITE },
                H::Center,
            );
        }
        let r = &self.latest;
        let m = snapshot;
        let (headline, metrics, title) = match self.tab {
            Tab::Cpu => (
                percent(m.cpu_percent),
                [
                    self.cpu_label(),
                    watts(m.cpu_watts),
                    format!("内核 {}", percent(r.cpu_kernel)),
                ],
                "CPU 占用最高的程序",
            ),
            Tab::Gpu => {
                let kind = match r.gpu_power_kind {
                    Some(GpuPowerKind::Core) => "核心",
                    Some(GpuPowerKind::Package) => "封装",
                    Some(GpuPowerKind::Board) => "整卡",
                    None => "",
                };
                (
                    percent(m.gpu_percent),
                    [
                        if r.gpu_name.is_empty() {
                            "未识别显卡".into()
                        } else {
                            r.gpu_name.clone()
                        },
                        m.gpu
                            .temp_c
                            .map_or_else(|| "温度 —".into(), |t| format!("{t:.0}°C")),
                        format!("{kind} {}", watts(m.gpu.power_w)),
                    ],
                    "显卡引擎",
                )
            }
            Tab::Memory => (
                percent(m.mem_percent()),
                [
                    format!("已用 {}", bytes(m.mem_used_bytes)),
                    format!(
                        "可用 {}",
                        bytes(m.mem_total_bytes.saturating_sub(m.mem_used_bytes))
                    ),
                    format!("缓存 {}", r.memory_cache.map_or_else(|| "—".into(), bytes)),
                ],
                "占用内存最多的程序",
            ),
            Tab::Disk => (
                percent(m.disk_percent),
                [
                    format!("读 {}", disk_speed(m.disk_read_mbps)),
                    format!("写 {}", disk_speed(m.disk_write_mbps)),
                    "活动时间".into(),
                ],
                "程序读写速率（含非磁盘 I/O）",
            ),
            Tab::Network => (
                "实时".into(),
                [
                    format!("↓ {}/s", bytes(m.down_bps)),
                    format!("↑ {}/s", bytes(m.up_bps)),
                    "当前网卡范围".into(),
                ],
                "今日流量",
            ),
            Tab::Overview => return true,
        };
        c.fill(37., 63., 344., 49., 10., Color32::from_white_alpha(13));
        c.centered_text(48., 86., &headline, 22., W::Bold, accent, H::Left);
        for (i, value) in metrics.iter().enumerate() {
            let (x, y, w) = [(126., 77., 144.), (278., 77., 96.), (126., 98., 125.)][i];
            c.centered_text(
                x,
                y,
                &c.fit(value, 10.5, W::Semibold, w),
                10.5,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            c.hit(x, y - 9., w, 18., ("perf-value", i))
                .on_hover_text(value);
        }
        match self.tab {
            Tab::Cpu => draw_cores(c, &r.cores, accent),
            Tab::Memory => {
                let pool = r.memory_kernel.map_or_else(|| "—".into(), bytes);
                c.centered_text(
                    370.,
                    98.,
                    &format!("非分页池 {pool}"),
                    9.5,
                    W::Regular,
                    theme::GRAY,
                    H::Right,
                );
            }
            Tab::Disk => {
                let volumes = r
                    .volumes
                    .iter()
                    .map(|v| format!("{}盘 {}%", v.letter, 100 * v.used / v.total.max(1)))
                    .collect::<Vec<_>>()
                    .join("  ");
                c.centered_text(
                    370.,
                    98.,
                    &c.fit(&volumes, 9.5, W::Regular, 152.),
                    9.5,
                    W::Regular,
                    theme::GRAY,
                    H::Right,
                );
                c.hit(218., 90., 152., 17., "performance-volumes")
                    .on_hover_text(volumes);
            }
            _ => {}
        }
        c.text(38., 128., title, 10.5, W::Semibold, theme::WHITE, H::Left);
        match self.tab {
            Tab::Cpu | Tab::Memory | Tab::Disk => {
                let programs = match self.tab {
                    Tab::Cpu => &r.by_cpu,
                    Tab::Memory => &r.by_memory,
                    _ => &r.by_io,
                };
                if programs.len() > 5 {
                    let page = c.hit(300., 114., 80., 18., "performance-rank-page");
                    if page.clicked() {
                        self.second_page = !self.second_page;
                    }
                    c.text(
                        379.,
                        128.,
                        if self.second_page {
                            "‹ 前五名"
                        } else {
                            "更多 ›"
                        },
                        10.,
                        W::Semibold,
                        accent,
                        H::Right,
                    );
                } else {
                    self.second_page = false;
                }
                if programs.is_empty() {
                    c.centered_text(
                        209.,
                        169.,
                        "等待下一次采样…",
                        11.,
                        W::Regular,
                        theme::GRAY,
                        H::Center,
                    );
                }
                for (row, (index, p)) in programs
                    .iter()
                    .enumerate()
                    .skip(if self.second_page { 5 } else { 0 })
                    .take(5)
                    .enumerate()
                {
                    let y = 141. + row as f32 * 17.;
                    let amount = match self.tab {
                        Tab::Cpu => format!("{:.1}%", p.cpu),
                        Tab::Memory => bytes(p.memory),
                        _ => format!("{}/s", bytes(p.io as u64)),
                    };
                    let hit = c
                        .hit(37., y - 8., 344., 16., ("performance-process", index))
                        .on_hover_text(p.executable_name());
                    if hit.hovered() {
                        c.fill(37., y - 8., 344., 16., 5., Color32::from_white_alpha(18));
                    }
                    c.centered_text(
                        42.,
                        y,
                        &format!("{:02}", index + 1),
                        9.,
                        W::Regular,
                        theme::DIM,
                        H::Left,
                    );
                    c.centered_text(
                        65.,
                        y,
                        &c.fit(p.display_name(), 10.5, W::Regular, 218.),
                        10.5,
                        W::Regular,
                        theme::WHITE,
                        H::Left,
                    );
                    c.centered_text(376., y, &amount, 10., W::Semibold, accent, H::Right);
                }
            }
            Tab::Gpu => {
                for (i, (name, value)) in r.gpu_engines.iter().take(6).enumerate() {
                    let x = 38. + (i % 2) as f32 * 175.;
                    let y = 142. + (i / 2) as f32 * 18.;
                    c.centered_text(x, y, name, 9.5, W::Regular, theme::GRAY, H::Left);
                    c.fill(x + 49., y - 2., 70., 4., 2., Color32::from_white_alpha(24));
                    c.fill(x + 49., y - 2., value * 0.70, 4., 2., accent);
                    c.centered_text(
                        x + 163.,
                        y,
                        &percent(Some(*value)),
                        10.,
                        W::Semibold,
                        accent,
                        H::Right,
                    );
                }
                if r.gpu_engines.is_empty() {
                    c.text(
                        38.,
                        153.,
                        "暂无可用的引擎计数器",
                        10.,
                        W::Regular,
                        theme::GRAY,
                        H::Left,
                    );
                }
                let dedicated = m.gpu.vram_used_bytes.zip(m.gpu.vram_total_bytes);
                for (i, (label, v)) in [("专用显存", dedicated), ("共享显存", r.shared_memory)]
                    .into_iter()
                    .enumerate()
                {
                    let y = 196. + i as f32 * 16.;
                    c.centered_text(38., y, label, 10., W::Regular, theme::GRAY, H::Left);
                    c.centered_text(
                        376.,
                        y,
                        &capacity(v),
                        10.,
                        W::Semibold,
                        theme::WHITE,
                        H::Right,
                    );
                }
            }
            Tab::Network => {
                let total = m.today_total();
                for (i, (label, v)) in [
                    ("下载", m.today_down_bytes),
                    ("上传", m.today_up_bytes),
                    ("合计", total),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 148. + i as f32 * 26.;
                    c.centered_text(38., y, label, 11., W::Regular, theme::GRAY, H::Left);
                    c.fill(82., y - 2., 184., 5., 2., Color32::from_white_alpha(23));
                    c.fill(
                        82.,
                        y - 2.,
                        184. * (v as f32 / total.max(1) as f32),
                        5.,
                        2.,
                        accent,
                    );
                    c.centered_text(376., y, &bytes(v), 11., W::Semibold, theme::WHITE, H::Right);
                }
            }
            Tab::Overview => {}
        }
        true
    }
}

fn disk_speed(value: Option<f32>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.1} MB/s"))
}

fn draw_cores(c: &Card, cores: &[f32], accent: Color32) {
    if cores.is_empty() {
        return;
    }
    let group = cores.len().div_ceil(24);
    let w = 110. / cores.len().div_ceil(group) as f32;
    for (i, chunk) in cores.chunks(group).enumerate() {
        let x = 260. + i as f32 * w;
        let value = chunk.iter().sum::<f32>() / chunk.len() as f32;
        let height = (value * 0.14).clamp(1., 14.);
        c.fill(x, 91., w - 1.5, 14., 1., Color32::from_white_alpha(15));
        c.fill(x, 105. - height, w - 1.5, height, 1., accent);
        let first = i * group + 1;
        let label = if chunk.len() == 1 {
            format!("逻辑处理器 {first}")
        } else {
            format!("逻辑处理器 {first}–{} 均值", first + chunk.len() - 1)
        };
        c.hit(x, 91., w, 14., ("perf-core", i))
            .on_hover_text(format!("{label} · {value:.1}%"));
    }
}
