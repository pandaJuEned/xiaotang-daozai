//! 从托盘恢复飞书前，核验原进程对应的可执行文件及其签名。
use std::{
    ffi::OsStr,
    fs::{File, OpenOptions},
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    process::{Command, Stdio},
};
use windows::{
    core::{Owned, PCWSTR},
    Win32::{
        Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE},
        Security::{
            Cryptography::{szOID_COMMON_NAME, CertGetNameStringW, CERT_NAME_ATTR_TYPE},
            GetTokenInformation, TokenElevation,
            WinTrust::{
                WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
                WTHelperProvDataFromStateData, WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2,
                WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL,
                WTD_CHOICE_FILE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
            },
            TOKEN_ELEVATION, TOKEN_QUERY,
        },
        Storage::FileSystem::FILE_SHARE_READ,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

fn expected_publisher(filename: &str, signer: &str) -> bool {
    filename.eq_ignore_ascii_case("Feishu.exe")
        && (signer.eq_ignore_ascii_case("Beijing Feishu Technology Co.,Ltd.")
            || signer.eq_ignore_ascii_case("Beijing Feishu Technology Co., Ltd."))
}

unsafe fn signer_matches(state: HANDLE, filename: &str) -> bool {
    let provider = WTHelperProvDataFromStateData(state);
    if provider.is_null() {
        return false;
    }
    let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
    if signer.is_null() {
        return false;
    }
    let Some(cert) = WTHelperGetProvCertFromChain(signer, 0).as_ref() else {
        return false;
    };
    if cert.pCert.is_null() {
        return false;
    }
    let mut name = [0u16; 128];
    let count = CertGetNameStringW(
        cert.pCert,
        CERT_NAME_ATTR_TYPE,
        0,
        Some(szOID_COMMON_NAME.as_ptr().cast()),
        Some(&mut name),
    ) as usize;
    count > 1
        && count <= name.len()
        && String::from_utf16(&name[..count - 1])
            .is_ok_and(|name| expected_publisher(filename, &name))
}

fn trusted_file(path: &Path, file: &File) -> bool {
    let Some(filename) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let no_window = HWND(INVALID_HANDLE_VALUE.0);
    unsafe {
        let valid = WinVerifyTrust(
            no_window,
            &mut policy,
            (&mut trust as *mut WINTRUST_DATA).cast(),
        ) == 0
            && signer_matches(trust.hWVTStateData, filename);
        trust.dwStateAction = WTD_STATEACTION_CLOSE;
        let _ = WinVerifyTrust(
            no_window,
            &mut policy,
            (&mut trust as *mut WINTRUST_DATA).cast(),
        );
        valid
    }
}

pub(crate) fn process_elevated() -> windows::core::Result<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        GetTokenInformation(
            *token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )?;
        Ok(elevation.TokenIsElevated != 0)
    }
}

pub(super) fn launch_feishu(path: &Path) -> Result<(), &'static str> {
    // 不让客户端继承岛仔可能拥有的管理员权限。
    if process_elevated().map_err(|_| "无法确认岛仔运行权限，请从托盘打开飞书")?
    {
        return Err("岛仔正以管理员身份运行，请从托盘打开飞书");
    }
    let path = std::fs::canonicalize(path).map_err(|_| "无法确认飞书程序路径")?;
    let dir = path.parent().ok_or("无法确认飞书安装目录")?;
    // 保持只共享读取的句柄直到启动完成，避免校验通过后程序被替换。
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&path)
        .map_err(|_| "无法读取飞书程序进行签名验证")?;
    if !trusted_file(&path, &file) {
        return Err("无法验证飞书签名，请从托盘手动打开");
    }
    Command::new(&path)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|_| "无法启动飞书，请从托盘手动打开")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feishu_launch_requires_the_exact_signing_publisher() {
        assert!(expected_publisher(
            "Feishu.exe",
            "Beijing Feishu Technology Co.,Ltd."
        ));
        assert!(expected_publisher(
            "FEISHU.EXE",
            "Beijing Feishu Technology Co., Ltd."
        ));
        assert!(!expected_publisher(
            "Feishu.exe",
            "Beijing Feishu Technology Co.,Ltd. Test"
        ));
        assert!(!expected_publisher(
            "other.exe",
            "Beijing Feishu Technology Co.,Ltd."
        ));
        let path = std::env::current_exe().unwrap();
        assert!(!trusted_file(&path, &File::open(&path).unwrap()));
    }
}
