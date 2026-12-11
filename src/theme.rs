//! 配色、字体与字号。
//!
//! 字体：拉丁/数字用 Segoe UI（Windows 原生 UI 字体，与原版 DirectWrite 渲染同源），
//! 中文回退到微软雅黑 UI，韩文回退到 Malgun Gothic。三档字重：常规 / 半粗 / 粗。
//! 非 Windows（开发机、录屏）按 `DAOZAI_FONT_DIR` → 常见系统路径依次查找
//! 度量兼容的 Selawik 与 Noto Sans SC。

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ---------- 颜色（原版逐像素取色，少量为审美微调） ----------
pub const RED: Color32 = Color32::from_rgb(242, 48, 70);
pub const RED_TOP: Color32 = Color32::from_rgb(253, 104, 92);
pub const BLUE: Color32 = Color32::from_rgb(62, 172, 248);
pub const BLUE_DEEP: Color32 = Color32::from_rgb(13, 69, 128);
pub const CYAN: Color32 = Color32::from_rgb(102, 219, 255);
pub const SOFT_GREEN: Color32 = Color32::from_rgb(118, 196, 151);
pub const GREEN: Color32 = Color32::from_rgb(48, 209, 88);
/// 健康页「久坐」模式的主色（与喝水的蓝成对）。
pub const SIT_GREEN: Color32 = Color32::from_rgb(70, 200, 125);
pub const CHARGE: Color32 = Color32::from_rgb(33, 235, 84);
pub const WHITE: Color32 = Color32::WHITE;
pub const GRAY: Color32 = Color32::from_rgb(178, 178, 186);
pub const DIM: Color32 = Color32::from_rgb(142, 142, 153);
pub const BTN: Color32 = Color32::from_rgb(40, 40, 43);
pub const BTN_HOVER: Color32 = Color32::from_rgb(56, 56, 60);
pub const CARD: Color32 = Color32::from_rgb(22, 22, 24);
pub const TRACK: Color32 = Color32::from_rgb(36, 36, 39);
pub const ARROW_BG: Color32 = Color32::from_rgb(48, 48, 51);
pub const WATER_TRACK: Color32 = Color32::from_rgb(15, 38, 64);
pub const YELLOW: Color32 = Color32::from_rgb(255, 196, 61);

pub fn alpha_blue(a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(BLUE.r(), BLUE.g(), BLUE.b(), (255.0 * a) as u8)
}

/// 字重档位。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum W {
    Regular,
    Semibold,
    Bold,
}

pub fn font(size: f32, w: W) -> FontId {
    match w {
        W::Regular => FontId::proportional(size),
        W::Semibold => FontId::new(size, FontFamily::Name("semibold".into())),
        W::Bold => FontId::new(size, FontFamily::Name("bold".into())),
    }
}

/// 字号表（逻辑点）。汉字天然比拉丁字母「显大」，中文字号单独一套，
/// 让两种文字的视觉重量一致，而不是硬把墨高压到拉丁大写高度。
pub mod size {
    pub const TITLE: f32 = 14.5; // 页标题（中文）
    pub const DATE: f32 = 11.0; // 顶栏日期
    pub const CLOCK: f32 = 12.5; // 顶栏时钟
    pub const PILL_CLOCK: f32 = 15.5; // 药丸时钟
    pub const HERO: f32 = 29.0; // 大数字（25:00 / 0.1 / 0/0）
    pub const BODY: f32 = 11.5; // 正文、按钮
    pub const SMALL: f32 = 11.0; // 说明
    pub const TINY: f32 = 10.0; // 脚注、坐标轴
}

struct Face {
    path: PathBuf,
    index: u32,
}

fn find(cands: &[(&str, u32)], dirs: &[PathBuf]) -> Option<Face> {
    for (name, index) in cands {
        let p = Path::new(name);
        if p.is_absolute() && p.exists() {
            return Some(Face { path: p.to_path_buf(), index: *index });
        }
        for d in dirs {
            let q = d.join(name);
            if q.exists() {
                return Some(Face { path: q, index: *index });
            }
        }
    }
    None
}

fn font_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(d) = std::env::var("DAOZAI_FONT_DIR") {
        v.push(PathBuf::from(d));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            v.push(d.join("fonts"));
        }
    }
    v.push(PathBuf::from("assets/fonts"));
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    v.push(PathBuf::from(windir).join("Fonts"));
    #[cfg(target_os = "macos")]
    for d in ["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"] {
        v.push(PathBuf::from(d));
    }
    for d in [
        "/usr/share/fonts/google-noto-cjk",
        "/usr/share/fonts/opentype/noto",
        "/usr/share/fonts/noto-cjk",
        "/usr/share/fonts/truetype",
    ] {
        v.push(PathBuf::from(d));
    }
    v
}

/// PingFang SC 在系统里没有独立的 .ttc，只以「AssetsV2 移动资源」或字体服务私有目录的形式存在，
/// 名字带版本哈希，不能按固定路径写死；这几处都要扫一遍才能拿到可用文件。
#[cfg(target_os = "macos")]
fn scan_font_files(names: &[&str]) -> Vec<PathBuf> {
    const DIRS: [&str; 4] = [
        "/System/Library/Fonts",
        "/System/Library/Fonts/Supplemental",
        "/System/Library/PrivateFrameworks/FontServices.framework/Versions/A/Resources/Reserved",
        "/Library/Fonts",
    ];
    let mut out: Vec<PathBuf> = DIRS
        .iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| names.iter().any(|want| name.starts_with(want) && name.ends_with(".ttc")))
        })
        .collect();
    // 移动资源目录多一层哈希子目录，单独扫一层。
    for dir in ["/System/Library/AssetsV2/com_apple_MobileAsset_Font8"] {
        for sub in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            for nested in [sub.path(), sub.path().join("AssetData")] {
                for entry in std::fs::read_dir(nested).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.file_name().and_then(|name| name.to_str())
                        .is_some_and(|name| names.iter().any(|want| name.starts_with(want) && name.ends_with(".ttc")))
                    {
                        out.push(path);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

/// 读 .ttc 里第 `face` 个面的名字表，返回 PostScript 名（nameID 6）。
/// 同一文件常有 SC/TC/HK/MO 与 Watch 变体，按序号取会拿到别的语言或别的字号，必须按名字定位。
/// 坏记录一律跳过：不同面的记录顺序不一致，遇到一条越界就整体放弃会漏掉后面的正确名字。
#[cfg(target_os = "macos")]
fn face_postscript_name(bytes: &[u8], face: usize) -> Option<String> {
    let u16_at = |at: usize| bytes.get(at..at + 2).and_then(|b| b.try_into().ok()).map(u16::from_be_bytes);
    let u32_at = |at: usize| bytes.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes);
    let base = if bytes.get(..4)? == b"ttcf" {
        let count = u32_at(8)? as usize;
        if face >= count {
            return None;
        }
        u32_at(12 + face * 4)? as usize
    } else if face == 0 {
        0
    } else {
        return None;
    };
    let tables = u16_at(base + 4)? as usize;
    let mut name_table = None;
    for index in 0..tables {
        let record = base + 12 + index * 16;
        if bytes.get(record..record + 4)? == b"name" {
            name_table = Some(u32_at(record + 8)? as usize);
            break;
        }
    }
    let name = name_table?;
    let count = u16_at(name + 2)? as usize;
    let strings = name + u16_at(name + 4)? as usize;
    for record in 0..count {
        let at = name + 6 + record * 12;
        let field = |offset: usize| u16_at(at + offset);
        let (Some(platform), Some(name_id), Some(length), Some(offset)) =
            (field(0), field(6), field(8), field(10))
        else {
            continue;
        };
        if name_id != 6 || platform != 3 {
            continue;
        }
        let (start, length) = (strings + offset as usize, length as usize);
        let Some(raw) = bytes.get(start..start + length) else { continue };
        let text: String = raw
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .map(|unit| char::from_u32(unit as u32).unwrap_or('\u{fffd}'))
            .collect();
        return Some(text);
    }
    None
}

#[cfg(target_os = "macos")]
fn face_count(bytes: &[u8]) -> usize {
    if bytes.get(..4) == Some(b"ttcf") {
        bytes.get(8..12).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes).unwrap_or(1) as usize
    } else {
        1
    }
}

/// 在 .ttc 里按 PostScript 名找面序号。
#[cfg(target_os = "macos")]
fn face_index_for_postscript(path: &Path, want: &str) -> Option<u32> {
    let bytes = std::fs::read(path).ok()?;
    (0..face_count(&bytes))
        .find(|face| face_postscript_name(&bytes, *face).is_some_and(|name| name == want))
        .map(|face| face as u32)
}

/// 按 PostScript 名找字体面；找不到时退回第一个候选文件的第 0 面，至少保证有字形可画。
#[cfg(target_os = "macos")]
fn find_face(files: &[PathBuf], want: &str) -> Option<Face> {
    for path in files {
        if let Some(index) = face_index_for_postscript(path, want) {
            return Some(Face { path: path.clone(), index });
        }
    }
    files.first().map(|path| Face { path: path.clone(), index: 0 })
}

/// 各平台的中文 / 韩文字体候选。Windows 用雅黑、Mac 用苹方，度量都贴近系统原生 UI 字体。
fn cjk_faces() -> ([Option<Face>; 3], [Option<Face>; 2]) {
    #[cfg_attr(target_os = "macos", allow(unused_variables))]
    let dirs = font_dirs();
    #[cfg(target_os = "macos")]
    {
        let pingfang = scan_font_files(&["PingFang"]);
        // 苹方 SC 三档；取不到时退回冬青黑体。
        let cjk = if pingfang.is_empty() {
            let heiti = scan_font_files(&["STHeiti", "Hiragino Sans GB"]);
            [
                find_face(&heiti, "STHeitiSC-Light"),
                find_face(&heiti, "STHeitiSC-Medium"),
                find_face(&heiti, "HiraginoSansGB-W6"),
            ]
        } else {
            [
                find_face(&pingfang, "PingFangSC-Regular"),
                find_face(&pingfang, "PingFangSC-Medium"),
                find_face(&pingfang, "PingFangSC-Semibold"),
            ]
        };
        let gothic = scan_font_files(&["AppleSDGothicNeo"]);
        let korean = [find_face(&gothic, "AppleSDGothicNeo-Regular"), find_face(&gothic, "AppleSDGothicNeo-SemiBold")];
        (cjk, korean)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let cjk = [
            find(&[("msyh.ttc", 1), ("NotoSansSC-Regular.otf", 0), ("NotoSansCJK-Regular.ttc", 2)], &dirs),
            find(&[("msyhbd.ttc", 1), ("NotoSansSC-Medium.otf", 0), ("NotoSansCJK-Medium.ttc", 2)], &dirs),
            find(&[("msyhbd.ttc", 1), ("NotoSansSC-Bold.otf", 0), ("NotoSansCJK-Bold.ttc", 2)], &dirs),
        ];
        let korean = [
            find(&[("malgun.ttf", 0), ("NotoSansKR-Regular.otf", 0), ("NotoSansCJK-Regular.ttc", 1)], &dirs),
            find(&[("malgunbd.ttf", 0), ("malgun.ttf", 0), ("NotoSansKR-Bold.otf", 0), ("NotoSansCJK-Bold.ttc", 1)], &dirs),
        ];
        (cjk, korean)
    }
}

/// 装载三档字重。每档 = 拉丁字体 + 中文回退 + 韩文回退；缺哪个就跳过，最后兜底 egui 内置字体。
pub fn load_fonts(ctx: &egui::Context) {
    ctx.set_fonts(shared_fonts().clone());
}

fn shared_fonts()->&'static FontDefinitions {
    static FONTS:std::sync::OnceLock<FontDefinitions>=std::sync::OnceLock::new();
    FONTS.get_or_init(build_fonts)
}

#[cfg(windows)]
struct MappedFont {
    _source:std::fs::File,
    bytes:memmap2::Mmap,
}

#[cfg(windows)]
impl MappedFont {
    fn open(path:&Path)->std::io::Result<Self>{
        use std::os::windows::fs::OpenOptionsExt;
        // 保留文件句柄并禁止原地写入；允许系统以替换文件的方式更新字体。
        let source=std::fs::OpenOptions::new().read(true).share_mode(0x1|0x4).open(path)?;
        let bytes=unsafe{memmap2::Mmap::map(&source)?};
        Ok(Self{_source:source,bytes})
    }
}

fn font_bytes(path:&Path)->Option<&'static [u8]>{
    #[cfg(windows)]
    if let Ok(mapped)=MappedFont::open(path){
        // 所有字体由进程级 OnceLock 持有，映射和只读句柄与排版器同寿命。
        let mapped=Box::leak(Box::new(mapped));return Some(&mapped.bytes);
    }
    Some(Box::leak(std::fs::read(path).ok()?.into_boxed_slice()))
}



fn build_fonts()->FontDefinitions {
    #[cfg_attr(target_os = "macos", allow(unused_variables))]
    let dirs = font_dirs();
    #[cfg(target_os = "macos")]
    let latin = {
        let files = scan_font_files(&["HelveticaNeue"]);
        [
            find_face(&files, "HelveticaNeue"),
            find_face(&files, "HelveticaNeue-Medium"),
            find_face(&files, "HelveticaNeue-Bold"),
        ]
    };
    #[cfg(not(target_os = "macos"))]
    let latin = [
        find(&[("segoeui.ttf", 0), ("selawk.ttf", 0)], &dirs),
        find(&[("seguisb.ttf", 0), ("selawksb.ttf", 0), ("segoeuib.ttf", 0)], &dirs),
        find(&[("segoeuib.ttf", 0), ("selawkb.ttf", 0)], &dirs),
    ];

    let (cjk, korean) = cjk_faces();

    let mut fonts = FontDefinitions::default();
    let mut cache: Vec<(PathBuf, u32, String)> = Vec::new();
    let mut add = |fonts: &mut FontDefinitions, face: &Option<Face>, key: String| -> Option<String> {
        let face = face.as_ref()?;
        if let Some((_, _, k)) = cache.iter().find(|(p, i, _)| *p == face.path && *i == face.index) {
            return Some(k.clone());
        }
        let mut d = FontData::from_static(font_bytes(&face.path)?);
        d.index = face.index;
        fonts.font_data.insert(key.clone(), Arc::new(d));
        cache.push((face.path.clone(), face.index, key.clone()));
        Some(key)
    };

    let builtin = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let families = [
        FontFamily::Proportional,
        FontFamily::Name("semibold".into()),
        FontFamily::Name("bold".into()),
    ];
    for (i, fam) in families.iter().enumerate() {
        let mut list = Vec::new();
        if let Some(k) = add(&mut fonts, &latin[i], format!("latin{i}")) {
            list.push(k);
        }
        if let Some(k) = add(&mut fonts, &cjk[i], format!("cjk{i}")) {
            list.push(k);
        }
        if let Some(k) = add(&mut fonts, &korean[usize::from(i > 0)], format!("korean{i}")) {
            list.push(k);
        }
        list.extend(builtin.iter().cloned());
        fonts.families.insert(fam.clone(), list);
    }
    fonts
}

/// 各个原生窗口统一使用岛仔品牌图标，避免回落到框架默认图标。
pub fn app_icon()->std::sync::Arc<eframe::egui::IconData>{
    static ICON:std::sync::OnceLock<std::sync::Arc<eframe::egui::IconData>>=std::sync::OnceLock::new();
    ICON.get_or_init(||{
        let image=image::load_from_memory(include_bytes!("../assets/daozai-logo.png")).expect("岛仔图标资源应有效").thumbnail(128,128).to_rgba8();
        std::sync::Arc::new(eframe::egui::IconData{width:image.width(),height:image.height(),rgba:image.into_raw()})
    }).clone()
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn korean_titles_and_lyrics_have_glyphs_in_all_weights(){
        let ctx=eframe::egui::Context::default();
        super::load_fonts(&ctx);
        let _=ctx.run(Default::default(),|ctx|{
            for weight in [super::W::Regular,super::W::Semibold,super::W::Bold]{
                let font=super::font(14.0,weight);
                for ch in "눈, 코, 입 향기로운 숨을 담은 너의 코 사랑해 眼鼻嘴 TAEYANG ㄱㄴㅏ".chars().filter(|c|!c.is_whitespace()){
                    assert!(ctx.fonts(|f|f.has_glyph(&font,ch)),"缺少字形：{ch}，字体：{font:?}");
                }
            }
        });
    }

    #[cfg(windows)]
    #[test]
    fn mapped_fonts_prevent_in_place_writes_and_keep_shared_reads(){
        let path=std::env::temp_dir().join(format!("daozai-font-map-{}-{}.bin",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::write(&path,b"readonly font fixture").unwrap();
        let mapped=super::MappedFont::open(&path).unwrap();
        assert_eq!(&mapped.bytes[..],b"readonly font fixture");
        assert_eq!(std::fs::read(&path).unwrap(),b"readonly font fixture");
        assert!(std::fs::OpenOptions::new().write(true).open(&path).is_err(),"映射存活期间不能允许原地改写字体");
        drop(mapped);std::fs::remove_file(path).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn system_font_bytes_use_read_only_file_mapping(){
        #[link(name="kernel32")]
        unsafe extern "system"{
            fn K32GetMappedFileNameW(process:*mut core::ffi::c_void,address:*const core::ffi::c_void,buffer:*mut u16,size:u32)->u32;
        }
        let fonts=super::shared_fonts();let font=&fonts.font_data["cjk0"];
        let mut name=[0u16;1024];
        let count=unsafe{K32GetMappedFileNameW(windows::Win32::System::Threading::GetCurrentProcess().0,font.font.as_ptr().cast(),name.as_mut_ptr(),name.len()as u32)};
        assert!(count>0,"中文字体仍占用完整的私有堆副本，没有复用系统字体文件页");
        let name=String::from_utf16_lossy(&name[..count as usize]).to_lowercase();
        assert!([".ttc",".ttf",".otf"].iter().any(|suffix|name.ends_with(suffix)),"映射必须来自实际字体文件");
    }

    #[test]
    fn font_data_is_shared_across_contexts_without_owned_byte_copies(){
        let fonts=super::shared_fonts();
        assert!(fonts.font_data.values().all(|font|matches!(font.font,std::borrow::Cow::Borrowed(_))),"字体不能在每个排版上下文中产生完整副本");
        let cloned=fonts.clone();
        for (name,font) in &fonts.font_data {assert!(std::sync::Arc::ptr_eq(font,&cloned.font_data[name]));}
    }
}

#[cfg(all(test, target_os = "macos"))]
mod mac_font_tests {
    use super::*;
    #[test]
    fn macos_font_faces_cover_ui_and_cjk(){
        let (cjk,korean)=cjk_faces();
        for (label,faces) in [("cjk",&cjk[..]),("korean",&korean[..])]{
            for (i,face) in faces.iter().enumerate(){
                let face=face.as_ref().unwrap_or_else(||panic!("{label}[{i}] 没有找到字体"));
                assert!(face.path.exists(),"{label}[{i}] 字体文件不存在：{}",face.path.display());
            }
        }
        let ctx=egui::Context::default();
        load_fonts(&ctx);
        let _=ctx.run(Default::default(),|ctx|{
            for weight in [W::Regular,W::Semibold,W::Bold]{
                let font=font(14.0,weight);
                for ch in "岛仔音乐专注健康置办待办邮箱额度日程天气监控异地月日周一二三四五六汉字".chars(){
                    assert!(ctx.fonts(|f|f.has_glyph(&font,ch)),"缺少字形：{ch}，字体：{font:?}");
                }
                for ch in "0123456789:.-%/°".chars(){
                    assert!(ctx.fonts(|f|f.has_glyph(&font,ch)),"缺少数字字形：{ch}，字体：{font:?}");
                }
            }
        });
    }
}



