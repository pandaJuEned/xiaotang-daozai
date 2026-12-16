//! 仅使用编入岛仔的电量组件。首次释放或修复文件均须用户在设置中明确选择。
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

const CHOICE: &str = "bundled.enabled";
const EXE: &str = "daozai-halo.exe";

fn bundled() -> Option<&'static [u8]> {
    #[cfg(daozai_bundled_halo)]
    return Some(include_bytes!(concat!(env!("OUT_DIR"), "/daozai-halo.exe")));
    #[cfg(not(daozai_bundled_halo))]
    None
}

#[derive(Clone)]
pub(crate) struct Component {
    directory: PathBuf,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    busy: bool,
    // 在整个启用期间持有只读文件句柄，阻止文件被替换或修改。
    verified: Option<File>,
    error: Option<&'static str>,
}

pub(crate) struct Status {
    pub bundled: bool,
    pub busy: bool,
    pub enabled: bool,
    pub error: Option<&'static str>,
}

impl Component {
    pub(crate) fn load(directory: PathBuf) -> Self {
        let directory = std::path::absolute(&directory).unwrap_or(directory);
        let component = Self { directory, state: Default::default() };
        if bundled().is_some() && opted_in(&component.directory) {
            // 启动时只核对已有文件。即使曾经启用，缺失或版本变化也不自动重装。
            component.prepare(false, || {});
        }
        component
    }

    pub(crate) fn status(&self) -> Status {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Status {
            bundled: bundled().is_some(),
            busy: state.busy,
            enabled: state.verified.is_some(),
            error: state.error,
        }
    }

    pub(super) fn executable(&self) -> Option<PathBuf> {
        self.status().enabled.then(|| self.directory.join(EXE))
    }

    pub(crate) fn enable(&self, wake: impl FnOnce() + Send + 'static) {
        self.prepare(true, wake);
    }

    fn prepare(&self, install: bool, wake: impl FnOnce() + Send + 'static) {
        let Some(bytes) = bundled() else { return };
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.busy || state.verified.is_some() { return; }
            state.error = None;
            state.busy = true;
        }
        let this = self.clone();
        let task = std::thread::Builder::new().name("daozai-halo-verify".into()).spawn(move || {
            let result = prepare_local(&this.directory, bytes, install);
            let mut state = this.state.lock().unwrap_or_else(|e| e.into_inner());
            state.busy = false;
            match result {
                Ok(file) => state.verified = Some(file),
                Err(message) => state.error = Some(message),
            }
            drop(state);
            wake();
        });
        if task.is_err() {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.busy = false;
            state.error = Some("无法启动组件校验，请稍后重试");
        }
    }

    pub(crate) fn disable(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.busy { return; }
        state.verified = None;
        state.error = crate::model::atomic_write(&self.directory.join(CHOICE), b"0")
            .err().map(|_| "已停止本次采集，但未能保存关闭状态");
    }
}

fn opted_in(directory: &Path) -> bool {
    File::open(directory.join(CHOICE)).and_then(|file| {
        let mut choice = Vec::new();
        file.take(2).read_to_end(&mut choice)?;
        Ok(choice == b"1")
    }).unwrap_or(false)
}

fn prepare_local(directory: &Path, bytes: &[u8], install: bool) -> Result<File, &'static str> {
    let exe = directory.join(EXE);
    let existing = verify(&exe, bytes);
    if !install {
        return existing.map_err(|_| "本地组件缺失或与随包版本不一致，需重新启用");
    }
    let file = if let Ok(file) = existing {
        file
    } else {
        fs::create_dir_all(directory).and_then(|_| crate::model::atomic_write(&exe, bytes))
            .map_err(|_| "无法释放随包电量组件")?;
        verify(&exe, bytes).map_err(|_| "随包组件校验失败，已停止启用")?
    };
    crate::model::atomic_write(&directory.join(CHOICE), b"1").map_err(|_| "无法保存组件开关")?;
    Ok(file)
}

// 每次创建进程（含异常退出后的重试）都从同一份内嵌数据逐字节复核。
pub(super) fn verified_for_launch(path: &Path) -> io::Result<File> {
    let bytes = bundled().ok_or_else(|| io::Error::other("未内置电量组件"))?;
    if !path.parent().is_some_and(opted_in) { return Err(io::Error::other("电量组件已停用")); }
    verify(path, bytes)
}

fn verify(path: &Path, bytes: &[u8]) -> io::Result<File> {
    let mismatch = || io::Error::new(io::ErrorKind::InvalidData, "电量组件与随包版本不符");
    if !path.is_absolute() || bytes.is_empty() { return Err(mismatch()); }
    let mut file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() != bytes.len() as u64 { return Err(mismatch()); }
    let mut buffer = [0; 64 * 1024];
    for chunk in bytes.chunks(buffer.len()) {
        let actual = &mut buffer[..chunk.len()];
        file.read_exact(actual)?;
        if actual != chunk { return Err(mismatch()); }
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halo_missing_changed_and_disabled_files_are_not_silently_installed_or_run() {
        let root = PathBuf::from(env!("OUT_DIR")).join(format!("halo-fixture-{}", std::process::id()));
        let exe = root.join(EXE);
        let bytes = vec![0x57; 65_537];
        assert!(!opted_in(&root));
        assert!(prepare_local(&root, &bytes, false).is_err());
        assert!(!exe.exists());
        let file = prepare_local(&root, &bytes, true).unwrap();
        assert!(opted_in(&root));
        assert!(fs::write(&exe, b"changed").is_err());
        drop(file);
        assert!(prepare_local(&root, &bytes, false).is_ok());
        let mut changed = bytes.clone();
        *changed.last_mut().unwrap() ^= 1;
        fs::write(&exe, &changed).unwrap();
        assert!(prepare_local(&root, &bytes, false).is_err());
        assert_eq!(fs::read(&exe).unwrap(), changed);
        assert!(verified_for_launch(&exe).is_err());
        fs::write(&exe, &bytes[1..]).unwrap();
        assert!(verify(&exe, &bytes).is_err());
        fs::write(root.join(CHOICE), b"0").unwrap();
        assert!(!opted_in(&root));
        assert!(verified_for_launch(&exe).is_err());
        fs::remove_file(exe).unwrap();
        fs::remove_file(root.join(CHOICE)).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
