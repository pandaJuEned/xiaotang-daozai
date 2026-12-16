//! Windows 系统监控的本机性能明细。采样使用现有监控线程，进程信息只在本机展示。
mod panel;
mod windows;
pub(crate) use panel::Panel;
pub(crate) use windows::{
    pause_probe, pawnio_installed, start_cpu_probe, Sampler, NATIVE_CPU_AVAILABLE,
};

/// 一个程序（同名进程合并）在最近一秒的处理器占用和私有内存。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Process {
    /// 系统采样的原始映像名，保留扩展名及其大小写。
    pub name: String,
    pub system_title: Option<&'static str>,
    pub cpu: f32,
    pub memory: u64,
    /// 最近一秒的读写字节数（文件、管道等全部读写，不只磁盘）。
    pub io: f32,
    /// 同名进程里内存最多的那个进程，用来查找程序文件。
    pub pid: usize,
    pub created: i64,
    pub presentation: ProcessPresentation,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ProcessPresentation {
    pub description: Option<std::sync::Arc<str>>,
    pub path: Option<std::sync::Arc<str>>,
}

impl Process {
    pub(crate) fn display_name(&self) -> &str {
        self.system_title
            .or(self.presentation.description.as_deref())
            .unwrap_or_else(|| {
                let name = self.executable_name();
                match name.len().checked_sub(4) {
                    Some(end)
                        if name
                            .get(end..)
                            .is_some_and(|ext| ext.eq_ignore_ascii_case(".exe")) =>
                    {
                        &name[..end]
                    }
                    _ => name,
                }
            })
    }

    pub(crate) fn executable_name(&self) -> &str {
        &self.name
    }
}
#[cfg(test)]
#[test]
fn performance_program_name_preserves_sampled_filename_without_metadata() {
    for (image, title) in [
        ("Mixed.CaSe.EXE", "Mixed.CaSe"),
        ("System", "System"),
        ("Memory Compression", "Memory Compression"),
        ("工具", "工具"),
    ] {
        let program = Process {
            name: image.into(),
            ..Default::default()
        };
        assert_eq!(program.display_name(), title);
        assert_eq!(program.executable_name(), image);
    }
}

/// 一个本地固定磁盘分区的容量。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Volume {
    pub letter: char,
    pub used: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Reading {
    pub cpu_temp: Option<f32>,
    pub cpu_package_temp: bool,
    pub cpu_watts: Option<f32>,
    pub native_sensor_active: bool,
    pub gpu: Option<f32>,
    pub gpu_name: String,
    pub gpu_temp: Option<f32>,
    pub gpu_watts: Option<f32>,
    pub gpu_power_kind: Option<GpuPowerKind>,
    pub video_memory: Option<(u64, u64)>,
    /// 共享显存（显卡借用的系统内存）的已用和上限；核显主要用它。
    pub shared_memory: Option<(u64, u64)>,
    /// 各类显卡引擎（3D、视频解码……）的占用率，同类取最忙的那个。
    pub gpu_engines: Vec<(&'static str, f32)>,
    /// 处理器时间里内核态所占的百分比（相对全部逻辑处理器）。
    pub cpu_kernel: Option<f32>,
    /// 每个逻辑处理器的占用率。
    pub cores: Vec<f32>,
    /// 内存构成：系统缓存与内核常驻（非分页池）字节数。
    pub memory_cache: Option<u64>,
    pub memory_kernel: Option<u64>,
    /// 展开页打开时才统计的程序排行。
    pub by_cpu: Vec<Process>,
    pub by_memory: Vec<Process>,
    pub by_io: Vec<Process>,
    pub volumes: Vec<Volume>,
}
/// CPU、内存榜单按页显示。
pub(crate) const LIST_LEN: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GpuPowerKind {
    Board,
    Package,
    Core,
}

impl Reading {
    /// 只在确定是同一张卡时混用 NVML 和系统读数，避免把独显功耗安到核显上。
    pub(crate) fn gpu_info(
        &mut self,
        reader: Option<&crate::monitor_gpu::GpuReader>,
    ) -> crate::monitor::GpuInfo {
        let same = reader.filter(|gpu| {
            self.gpu_name.is_empty()
                || (gpu.single_card && self.gpu_name.eq_ignore_ascii_case(&gpu.name))
        });
        let mut info = same.map(|gpu| gpu.sample()).unwrap_or_default();
        if self.gpu_name.is_empty() {
            if let Some(gpu) = same {
                self.gpu_name.clone_from(&gpu.name);
            }
        }
        info.temp_c = self.gpu_temp.or(info.temp_c);
        if self.gpu_watts.is_some() {
            info.power_w = self.gpu_watts;
        } else if info.power_w.is_some() {
            self.gpu_power_kind = Some(GpuPowerKind::Board);
        }
        if let Some((used, total)) = self.video_memory {
            info.vram_used_bytes = Some(used);
            info.vram_total_bytes = Some(total);
        }
        info
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::monitor::{MonitorConfig, MonitorSnapshot};

    #[test]
    fn temperatures_and_power_keep_their_sources_separate() {
        let mut r = Reading {
            gpu_temp: Some(71.),
            gpu_watts: Some(36.),
            gpu_power_kind: Some(GpuPowerKind::Core),
            video_memory: Some((4 << 30, 8 << 30)),
            ..Default::default()
        };
        let mut s = MonitorSnapshot {
            gpu: r.gpu_info(None),
            cpu_temp_c: Some(60.),
            temperature_c: Some(48.),
            ..Default::default()
        };
        assert_eq!(s.temperature_summary().0, "CPU 60°C");
        assert_eq!(s.hottest_temp(), Some(71.));
        assert_eq!(s.gpu.power_w, Some(36.));
        assert_eq!(s.gpu.vram_used_bytes, Some(4 << 30));
        s.cpu_temp_c = None;
        assert_eq!(s.temperature_summary().0, "机身 48°C");
        s.temperature_c = None;
        assert_eq!(s.temperature_summary().0, "GPU 71°C");
    }

    #[test]
    fn cpu_sensor_preference_does_not_trigger_automatic_elevation() {
        let legacy: MonitorConfig = serde_json::from_str(r#"{"interval_ms":1500}"#).unwrap();
        assert!(legacy.cpu_sensors);
        let disabled = MonitorConfig {
            cpu_sensors: false,
            ..legacy
        };
        let restored: MonitorConfig =
            serde_json::from_slice(&serde_json::to_vec(&disabled).unwrap()).unwrap();
        assert_eq!(restored, disabled);
        let mut sampler = Sampler::default();
        let sample = sampler.sample(std::time::Instant::now(), false, restored.cpu_sensors);
        assert_eq!(
            (
                sample.cpu_temp,
                sample.cpu_watts,
                sample.native_sensor_active
            ),
            (None, None, false)
        );
    }
}
