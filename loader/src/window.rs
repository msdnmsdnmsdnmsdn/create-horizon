//! 原生窗口安装器（egui / eframe）：真正的桌面窗口，不依赖浏览器、不套 Web。
//!
//! 流程与 Fabric Installer 一致：选择游戏目录 / 版本文件夹 → 列出可选版本 → 设置选项 →
//! 「仅预览」或「开始安装」→ 复制新版本并注入加载器。
//!
//! 与绘制无关的状态逻辑（`LauncherState`、`DirBrowser`、`report_lines`）都是普通 Rust 函数，
//! 可在无显示环境（CI）下用单元测试覆盖；只有 `run()` 需要窗口系统。

use crate::install::{self, InstallReport, InstallRequest};
use eframe::egui;
use std::fs;
use std::path::{Path, PathBuf};

/// 常见系统的中日韩字体候选（egui 默认字体不含中文，必须补一份，否则界面是方框）。
pub const CJK_FONT_CANDIDATES: &[&str] = &[
    // Linux
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Medium.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/arphic/uming.ttc",
    // Windows
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\msyh.ttf",
    "C:\\Windows\\Fonts\\simhei.ttf",
    "C:\\Windows\\Fonts\\simsun.ttc",
    "C:\\Windows\\Fonts\\Deng.ttf",
    // macOS
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/STHeiti Medium.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_version: bool,
}

/// 文件夹浏览弹窗的数据。
#[derive(Clone, Debug)]
pub struct DirBrowser {
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub dirs: Vec<DirEntry>,
    pub kind_minecraft_root: bool,
    pub kind_version_folder: bool,
    pub kind_versions_dir: bool,
    pub error: Option<String>,
}

/// 读取一个目录供浏览弹窗显示。
pub fn list_subdirs(path: &Path) -> DirBrowser {
    let mut browser = DirBrowser {
        path: path.to_path_buf(),
        parent: path.parent().map(Path::to_path_buf),
        dirs: Vec::new(),
        kind_minecraft_root: path.join("versions").is_dir(),
        kind_version_folder: install::version_json_in_dir(path).is_some(),
        kind_versions_dir: false,
        error: None,
    };
    match fs::read_dir(path) {
        Ok(rd) => {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let is_version = install::version_json_in_dir(&p).is_some();
                    browser.dirs.push(DirEntry {
                        name: entry.file_name().to_string_lossy().to_string(),
                        path: p,
                        is_version,
                    });
                }
            }
            browser.dirs.sort_by(|a, b| a.name.cmp(&b.name));
            browser.kind_versions_dir = browser.dirs.iter().any(|d| d.is_version);
        }
        Err(e) => browser.error = Some(format!("无法读取 {}: {e}", path.display())),
    }
    browser
}

/// 安装结果面板的文本行（`report_lines` 由 GUI 和测试共用）。
pub fn report_lines(r: &InstallReport) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(format!("所选版本: {}  ({})", r.original_version, r.original_dir.display()));
    lines.push(format!("新版本 id: {}", r.new_version_id));
    lines.push(format!("{}: {}", if r.dry_run { "将创建" } else { "已创建" }, r.new_dir.display()));
    if let Some((from, to)) = &r.renamed_jar {
        lines.push(format!("重命名 jar: {from} -> {to}"));
    }
    lines.push(format!("注入字段: {}", r.injected.join(", ")));
    if let Some(jar) = &r.library_jar {
        lines.push(format!("{}加载器 jar: {}", if r.dry_run { "将放置" } else { "已放置" }, jar.display()));
    }
    if let Some(p) = &r.profile_updated {
        lines.push(format!("{}启动配置: {}", if r.dry_run { "将写入" } else { "已写入" }, p.display()));
    }
    lines.push(String::new());
    lines.push(format!("复制的文件 ({}):", r.copied_files.len()));
    for f in &r.copied_files {
        lines.push(format!("  + {f}"));
    }
    for w in &r.warnings {
        lines.push(format!("警告: {w}"));
    }
    lines
}

/// 窗口里的全部状态（与绘制解耦，便于测试）。
#[derive(Clone, Debug)]
pub struct LauncherState {
    pub path: String,
    pub loader_version: String,
    pub versions: Vec<install::VersionSummary>,
    pub selected: Option<String>,
    pub layout_info: String,
    pub load_error: Option<String>,
    pub new_id: String,
    pub new_id_touched: bool,
    pub loader_jar: String,
    pub profile: bool,
    pub force: bool,
    pub result: Option<Result<InstallReport, String>>,
    pub browser: Option<DirBrowser>,
}

impl LauncherState {
    pub fn new(initial_path: Option<String>, loader_version: impl Into<String>) -> Self {
        let mut state = Self {
            path: initial_path.unwrap_or_default(),
            loader_version: loader_version.into(),
            versions: Vec::new(),
            selected: None,
            layout_info: String::new(),
            load_error: None,
            new_id: String::new(),
            new_id_touched: false,
            loader_jar: String::new(),
            profile: true,
            force: false,
            result: None,
            browser: None,
        };
        if !state.path.trim().is_empty() {
            state.load_versions();
        }
        state
    }

    pub fn default_new_id(&self, version: &str) -> String {
        format!("horizon-loader-{}-{}", self.loader_version.trim(), version)
    }

    /// 读取 `path` 指向的目录/版本并刷新版本列表；成功返回 true。
    pub fn load_versions(&mut self) -> bool {
        let path = self.path.trim().to_string();
        if path.is_empty() {
            self.load_error = Some("请先填写游戏目录或版本文件夹路径，或点「浏览…」选择。".into());
            return false;
        }
        match install::inspect_path(Path::new(&path)) {
            Ok(info) => {
                self.versions = info.versions.clone();
                self.load_error = None;
                match &info.minecraft_root {
                    Some(root) => {
                        self.layout_info = format!(
                            "Minecraft 目录: {}  ·  versions: {}  ·  共 {} 个版本",
                            root.display(),
                            info.versions_dir.display(),
                            self.versions.len()
                        );
                    }
                    None => {
                        self.layout_info = format!(
                            "versions 目录: {}  ·  共 {} 个版本",
                            info.versions_dir.display(),
                            self.versions.len()
                        );
                    }
                }
                let preferred = info
                    .direct_version
                    .as_ref()
                    .map(|v| v.id.clone())
                    .or_else(|| {
                        self.versions
                            .iter()
                            .find(|v| !v.is_loader_injected())
                            .or_else(|| self.versions.first())
                            .map(|v| v.id.clone())
                    });
                self.selected = None;
                if let Some(id) = preferred {
                    self.select_version(&id);
                }
                true
            }
            Err(e) => {
                self.versions.clear();
                self.selected = None;
                self.layout_info.clear();
                self.load_error = Some(e.to_string());
                false
            }
        }
    }

    /// 选中一个版本（若用户没手动改过新版本名，同步更新默认新版本名）。
    pub fn select_version(&mut self, id: &str) {
        self.selected = Some(id.to_string());
        if !self.new_id_touched {
            self.new_id = self.default_new_id(id);
        }
    }

    /// 从当前状态构造安装请求。
    pub fn build_request(&self, dry_run: bool) -> InstallRequest {
        let mut req = InstallRequest::new(self.path.trim());
        req.version = self.selected.clone();
        let new_id = self.new_id.trim();
        req.new_id = if new_id.is_empty() { None } else { Some(new_id.to_string()) };
        let lv = self.loader_version.trim();
        if !lv.is_empty() {
            req.loader_version = lv.to_string();
        }
        let jar = self.loader_jar.trim();
        req.loader_jar = if jar.is_empty() { None } else { Some(PathBuf::from(jar)) };
        req.profile = self.profile;
        req.force = self.force;
        req.dry_run = dry_run;
        req
    }

    /// 执行预览或安装；安装成功后刷新版本列表（保留结果面板）。
    pub fn run_install(&mut self, dry_run: bool) {
        if self.path.trim().is_empty() {
            self.result = Some(Err("请先填写游戏目录或版本文件夹路径，并点「加载版本」。".into()));
            return;
        }
        if self.selected.is_none() && !self.versions.is_empty() {
            self.result = Some(Err("请先选择一个版本。".into()));
            return;
        }
        let req = self.build_request(dry_run);
        match install::install(&req) {
            Ok(report) => {
                self.result = Some(Ok(report));
                if !dry_run {
                    self.refresh_after_install();
                }
            }
            Err(e) => self.result = Some(Err(e.to_string())),
        }
    }

    fn refresh_after_install(&mut self) {
        let keep_selected = self.selected.clone();
        if self.load_versions() {
            if let Some(sel) = keep_selected {
                if self.versions.iter().any(|v| v.id == sel) {
                    self.select_version(&sel);
                }
            }
        }
    }

    /// 打开目录浏览弹窗（路径不存在时退到当前目录）。
    pub fn open_browser(&mut self, start: Option<&str>) {
        let candidate = start
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        self.browser = Some(list_subdirs(&candidate));
    }

    /// 浏览弹窗里点「选择当前文件夹」。
    pub fn browser_pick_current(&mut self) {
        if let Some(b) = self.browser.take() {
            self.path = b.path.display().to_string();
            self.new_id_touched = false;
            self.load_versions();
        }
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for path in CJK_FONT_CANDIDATES {
        if let Ok(bytes) = fs::read(path) {
            let data = egui::FontData::from_owned(bytes);
            fonts.font_data.insert("cjk".to_owned(), std::sync::Arc::new(data));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("cjk".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("cjk".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

pub struct InstallerApp {
    pub state: LauncherState,
}

impl InstallerApp {
    pub fn new(state: LauncherState) -> Self {
        Self { state }
    }
}

impl eframe::App for InstallerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(8.0);
            ui.heading("Horizon Loader 安装器");
            ui.label("选择版本文件夹 -> 复制一份新的 -> 注入加载器（不改动原版本）");
            ui.add_space(6.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let s = &mut self.state;
                let mut do_load = false;
                let mut open_browser = false;
                let mut select_version: Option<String> = None;

                ui.group(|ui| {
                    ui.strong("1. 选择游戏目录 / 版本文件夹");
                    ui.horizontal(|ui| {
                        ui.label("路径:");
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut s.path)
                                .desired_width(460.0)
                                .hint_text("/home/me/.minecraft 或 .../versions/1.21.1"),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            do_load = true;
                        }
                        if ui.button("浏览…").clicked() {
                            open_browser = true;
                        }
                        if ui.button("加载版本").clicked() {
                            do_load = true;
                        }
                    });

                    if let Some(err) = &s.load_error {
                        ui.colored_label(egui::Color32::from_rgb(255, 120, 120), err);
                    }
                    if !s.layout_info.is_empty() {
                        ui.colored_label(egui::Color32::from_gray(160), &s.layout_info);
                    }

                    if s.path.trim().is_empty() {
                        ui.colored_label(
                            egui::Color32::from_gray(160),
                            "填写路径后点「加载版本」，或点「浏览…」逐级选择文件夹。",
                        );
                    } else if s.versions.is_empty() && s.load_error.is_none() {
                        ui.colored_label(egui::Color32::from_gray(160), "这个目录里没有找到版本。");
                    }

                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for v in &s.versions {
                            let selected = s.selected.as_deref() == Some(v.id.as_str());
                            let mut tags = Vec::new();
                            if v.is_loader_injected() {
                                tags.push("已注入加载器");
                            }
                            if v.has_jar {
                                tags.push("有 jar");
                            }
                            if let Some(parent) = &v.inherits_from {
                                tags.push("inheritsFrom");
                                let _ = parent;
                            }
                            let label = format!(
                                "{}  {}  —  {}",
                                v.id,
                                if tags.is_empty() { String::new() } else { format!("[{}]", tags.join(" / ")) },
                                v.dir.display()
                            );
                            if ui.selectable_label(selected, label).clicked() {
                                select_version = Some(v.id.clone());
                            }
                        }
                    });
                });

                ui.add_space(8.0);
                ui.group(|ui| {
                    ui.strong("2. 安装选项");
                    ui.label("新版本名称（留空则用 horizon-loader-<加载器版本>-<所选版本>）:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut s.new_id).desired_width(f32::INFINITY))
                        .changed()
                    {
                        s.new_id_touched = true;
                    }
                    ui.horizontal(|ui| {
                        ui.label("加载器版本:");
                        ui.add(egui::TextEdit::singleline(&mut s.loader_version).desired_width(90.0));
                        ui.label("加载器 jar（可选）:");
                        ui.add(
                            egui::TextEdit::singleline(&mut s.loader_jar)
                                .desired_width(300.0)
                                .hint_text("留空则不放置 jar"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut s.profile, "写入 launcher_profiles.json 启动配置");
                        ui.checkbox(&mut s.force, "覆盖已存在的目标版本");
                    });
                });

                let mut action: Option<bool> = None; // Some(true)=预览, Some(false)=安装
                let mut refresh = false;
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("开始安装").clicked() {
                        action = Some(false);
                    }
                    if ui.button("仅预览（不写入）").clicked() {
                        action = Some(true);
                    }
                    if ui.button("刷新版本列表").clicked() {
                        refresh = true;
                    }
                });

                if let Some(err) = &s.load_error {
                    let _ = err;
                }

                ui.add_space(10.0);
                if let Some(res) = &s.result {
                    ui.separator();
                    ui.strong("3. 安装结果");
                    match res {
                        Ok(r) => {
                            let text = if r.dry_run {
                                format!("预览完成（未写入任何文件）：{}", r.new_version_id)
                            } else {
                                format!("安装完成：{}", r.new_version_id)
                            };
                            ui.colored_label(egui::Color32::from_rgb(110, 200, 140), text);
                            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                for line in report_lines(r) {
                                    ui.monospace(line);
                                }
                            });
                        }
                        Err(e) => {
                            ui.colored_label(egui::Color32::from_rgb(255, 110, 110), "安装失败");
                            ui.monospace(e);
                        }
                    }
                }

                // 交互动作放到借用结束后再执行
                if open_browser {
                    let path = s.path.clone();
                    s.open_browser(Some(&path));
                }
                if let Some(id) = select_version {
                    s.select_version(&id);
                }
                if do_load {
                    s.load_versions();
                }
                if refresh {
                    s.load_versions();
                }
                if let Some(dry) = action {
                    s.run_install(dry);
                }
            });
        });

        // 文件夹浏览弹窗
        let mut browser_action: Option<BrowserAction> = None;
        if let Some(browser) = &self.state.browser {
            let mut open = true;
            egui::Window::new("选择文件夹")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(620.0)
                .show(ctx, |ui| {
                    ui.label(format!("当前: {}", browser.path.display()));
                    if browser.kind_minecraft_root {
                        ui.colored_label(egui::Color32::from_rgb(120, 220, 160), "检测到 Minecraft 目录（含 versions/）");
                    } else if browser.kind_versions_dir {
                        ui.colored_label(egui::Color32::from_rgb(120, 220, 160), "检测到 versions 目录");
                    } else if browser.kind_version_folder {
                        ui.colored_label(egui::Color32::from_rgb(120, 220, 160), "检测到版本文件夹");
                    }
                    if let Some(err) = &browser.error {
                        ui.colored_label(egui::Color32::from_rgb(255, 110, 110), err);
                    }
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for d in &browser.dirs {
                            let label = format!("[目录] {}{}", d.name, if d.is_version { "  [版本]" } else { "" });
                            if ui.selectable_label(false, label).clicked() {
                                browser_action = Some(BrowserAction::Enter(d.path.clone()));
                            }
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.add_enabled(browser.parent.is_some(), egui::Button::new("上一级")).clicked() {
                            if let Some(p) = &browser.parent {
                                browser_action = Some(BrowserAction::Enter(p.clone()));
                            }
                        }
                        if ui.button("选择当前文件夹").clicked() {
                            browser_action = Some(BrowserAction::Pick);
                        }
                        if ui.button("取消").clicked() {
                            browser_action = Some(BrowserAction::Cancel);
                        }
                    });
                });
            if !open {
                browser_action = Some(BrowserAction::Cancel);
            }
        }
        match browser_action {
            Some(BrowserAction::Enter(p)) => {
                self.state.browser = Some(list_subdirs(&p));
            }
            Some(BrowserAction::Pick) => self.state.browser_pick_current(),
            Some(BrowserAction::Cancel) => self.state.browser = None,
            None => {}
        }
    }
}

enum BrowserAction {
    Enter(PathBuf),
    Pick,
    Cancel,
}

/// 启动原生窗口安装器（阻塞直到窗口关闭）。
pub fn run(initial_path: Option<PathBuf>, loader_version: &str) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 780.0])
            .with_min_inner_size([760.0, 560.0])
            .with_title("Horizon Loader 安装器"),
        ..Default::default()
    };
    let state = LauncherState::new(
        initial_path.map(|p| p.display().to_string()),
        loader_version.to_string(),
    );
    eframe::run_native(
        "Horizon Loader 安装器",
        options,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(InstallerApp::new(state)))
        }),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmpdir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("horizon-loader-win-{tag}-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_mc(tag: &str) -> PathBuf {
        let root = tmpdir(tag);
        for id in ["1.21.1", "1.20.1"] {
            let dir = root.join("versions").join(id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join(format!("{id}.json")),
                format!(r#"{{"id":"{id}","mainClass":"net.minecraft.client.main.Main","libraries":[]}}"#),
            )
            .unwrap();
            fs::write(dir.join(format!("{id}.jar")), b"jar").unwrap();
        }
        fs::write(root.join("launcher_profiles.json"), r#"{"profiles":{}}"#).unwrap();
        root
    }

    #[test]
    fn state_loads_versions_selects_and_builds_request() {
        let root = fake_mc("state");
        let mut st = LauncherState::new(Some(root.display().to_string()), "0.1.0");
        assert_eq!(st.versions.len(), 2, "{:?}", st.load_error);
        assert_eq!(st.selected.as_deref(), Some("1.20.1"), "默认选第一个未注入的版本");
        assert_eq!(st.new_id, "horizon-loader-0.1.0-1.20.1");
        assert!(st.layout_info.contains("Minecraft 目录"));

        st.select_version("1.21.1");
        assert_eq!(st.new_id, "horizon-loader-0.1.0-1.21.1");
        // 用户手动改过新版本名后不再自动覆盖
        st.new_id = "my-version".into();
        st.new_id_touched = true;
        st.select_version("1.20.1");
        assert_eq!(st.new_id, "my-version");

        let req = st.build_request(true);
        assert_eq!(req.version.as_deref(), Some("1.20.1"));
        assert_eq!(req.new_id.as_deref(), Some("my-version"));
        assert!(req.dry_run);
        assert_eq!(req.loader_version, "0.1.0");
    }

    #[test]
    fn state_preview_then_install_updates_result_and_refreshes_versions() {
        let root = fake_mc("run");
        let mut st = LauncherState::new(Some(root.display().to_string()), "0.1.0");
        st.select_version("1.21.1");

        // 预览：不写盘
        st.run_install(true);
        let preview = st.result.as_ref().unwrap().as_ref().unwrap();
        assert!(preview.dry_run);
        assert!(!root.join("versions/horizon-loader-0.1.0-1.21.1").exists());
        let lines = report_lines(preview);
        assert!(lines.iter().any(|l| l.contains("重命名 jar")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("注入字段")), "{lines:?}");

        // 安装：写盘并刷新版本列表（保留原选中）
        st.run_install(false);
        let done = st.result.as_ref().unwrap().as_ref().unwrap();
        assert!(!done.dry_run);
        assert_eq!(done.new_version_id, "horizon-loader-0.1.0-1.21.1");
        assert!(root.join("versions/horizon-loader-0.1.0-1.21.1/horizon-loader-0.1.0-1.21.1.json").is_file());
        assert_eq!(st.versions.len(), 3);
        assert!(st.versions.iter().any(|v| v.id == "horizon-loader-0.1.0-1.21.1" && v.is_loader_injected()));
        assert_eq!(st.selected.as_deref(), Some("1.21.1"));

        // 再装一次（无 force）→ 失败结果
        st.run_install(false);
        assert!(st.result.as_ref().unwrap().is_err());

        // 空白路径/未选版本的错误提示
        let mut empty = LauncherState::new(None, "0.1.0");
        empty.run_install(false);
        assert!(empty.result.as_ref().unwrap().is_err());
    }

    #[test]
    fn directory_browser_lists_and_picks() {
        let root = fake_mc("browse");
        let mut st = LauncherState::new(None, "0.1.0");
        st.open_browser(Some(root.to_str().unwrap()));
        let b = st.browser.as_ref().unwrap();
        assert!(b.kind_minecraft_root);
        assert_eq!(b.dirs.len(), 1);
        assert_eq!(b.dirs[0].name, "versions");

        // 进入 versions 目录
        let versions_dir = root.join("versions");
        st.browser = Some(list_subdirs(&versions_dir));
        let b = st.browser.as_ref().unwrap();
        assert!(b.kind_versions_dir);
        assert!(b.dirs.iter().any(|d| d.name == "1.21.1" && d.is_version));
        assert_eq!(b.parent.as_deref(), Some(root.as_path()));

        // 进入一个版本文件夹
        st.browser = Some(list_subdirs(&versions_dir.join("1.21.1")));
        assert!(st.browser.as_ref().unwrap().kind_version_folder);
        st.browser_pick_current();
        assert!(st.browser.is_none());
        assert_eq!(st.versions.len(), 2);
        assert_eq!(st.selected.as_deref(), Some("1.21.1"));
    }
}