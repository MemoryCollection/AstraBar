//! Dioxus 设置窗口的内存状态：配置草稿 + 页面瞬态 UI 状态。
//! 数据字段定义；WebView2 页面不持有 GPUI InputState/滑块实体。

use astrabar::core::calendar::model::FeishuConfig;
use astrabar::core::config::MailAccount;
use astrabar::core::weather::QWeatherConfig;
use astrabar::core::wifi_locations::WifiLocationConfig;
use astrabar::mail_ipc::WatchStatusFile;

use crate::config::{
    load_accounts, load_feishu, load_start_pins, load_weather_config, load_tray_snapshot, DockConfig,
    GeneralSettings, ModuleFlags, StartPin,
};

use base64::Engine as _;

/// 设置窗口所在会话的系统 DPI；96 是设计基准。非 Windows 编译只用于测试。
pub fn system_dpi() -> u32 {
    #[cfg(windows)]
    unsafe {
        windows::Win32::UI::HiDpi::GetDpiForSystem().max(48)
    }
    #[cfg(not(windows))]
    {
        96
    }
}

/// 系统 DPI 相对 96 设计基准的倍率；也是 WebView2 会施加的 device scale factor。
pub fn system_scale(dpi: u32) -> f32 {
    (dpi.max(48) as f32) / 96.0
}

/// WebView2 自身已按 device scale factor 放大 CSS 像素：开启跟随时不再补偿（1.0），
/// 关闭时用倒数抵消，让设置窗口内容与物理尺寸都锁在设计尺寸。
/// 抽成纯函数，便于在没有 Win32 的测试里验证开关语义。
pub fn dpi_zoom(follow: bool, dpi: u32) -> f32 {
    if follow {
        1.0
    } else {
        (1.0 / system_scale(dpi)).clamp(0.33, 2.0)
    }
}

pub const PAGES: [&str; 9] =
    ["常规", "顶部胶囊", "Dock", "天气", "邮箱", "日历", "剪贴板", "开始菜单", "微信"];

#[derive(Clone, Default)]
pub struct AccountDraft {
    pub provider_key: String,
    pub email: String,
    pub password: String,
    pub imap_host: String,
    pub imap_port: String,
    pub smtp_host: String,
    pub smtp_port: String,
    pub mailbox: String,
}

#[derive(Clone)]
pub struct TrayRow {
    pub key: String,
    pub name: String,
    pub hidden: bool,
}

/// 微信快照列表的一行（把 core 的 profile 摊平，头像转成 data URL）。
#[derive(Clone, Default)]
pub struct WeChatRow {
    pub id: String,
    pub nickname: String,
    pub backup_time: String,
    pub files: usize,
    pub logged_in: bool,
    pub avatar: String,
}

#[derive(Clone)]
pub struct SettingsState {
    pub general: GeneralSettings,
    pub modules: ModuleFlags,
    pub dock: DockConfig,
    pub weather: QWeatherConfig,
    pub accounts: Vec<MailAccount>,
    pub start_pins: Vec<StartPin>,
    pub tray_rows: Vec<TrayRow>,
    /// 微信快照页：列表、状态与输入。
    pub wechat_rows: Vec<WeChatRow>,
    pub wechat_status: String,
    pub wechat_nickname: String,
    pub wechat_delete_armed: Option<String>,
    pub wechat_busy: bool,
    pub page: usize,
    pub notice: String,
    pub weather_status: String,
    pub city_search: String,
    pub city_rows: Vec<(String, String)>,
    /// WiFi→定位绑定配置（与 core 共用同一份 json 结构）。
    pub wifi: WifiLocationConfig,
    /// 进入天气页时检测到的当前 WiFi 名称，供「绑定当前 WiFi」用。
    pub current_ssid: String,
    /// 新建绑定时选中的定位（默认当前天气 location）。
    pub wifi_bind_location: String,
    pub mail_status: String,
    /// 飞书日历配置（App ID/Secret/令牌/提醒提前量）。
    pub feishu: FeishuConfig,
    pub feishu_status: String,
    /// OAuth 授权中：本地回调服务在跑，按钮禁用。
    pub feishu_authorizing: bool,
    pub start_status: String,
    /// 添加新固定项时是否勾选「以管理员身份运行」。
    pub start_admin_next: bool,
    pub mail_form_open: bool,
    pub combo_expanded: bool,
    pub editing_id: Option<String>,
    pub delete_armed_index: Option<usize>,
    /// watch 进程心跳状态：圆点只认它，测试连通结果只写 mail_status 文本。
    pub watch_status: WatchStatusFile,
    pub draft: AccountDraft,
    /// 0=字号 1=胶囊字号 2=胶囊缩放 3=Dock缩放，均为整数百分比。
    pub pct: [i32; 4],
    /// CSS zoom：让「界面字号」整页等比缩放，无需重启。
    pub ui_scale: f32,
    /// 系统 DPI 驱动的第二级 zoom；关闭跟随时恒为 1.0。
    pub dpi_zoom: f32,
}

impl SettingsState {
    pub fn load() -> Self {
        let general = GeneralSettings::load();
        let dock = DockConfig::load();
        let pct = [
            (general.settings_font_scale * 100.0).round() as i32,
            (general.capsule_font_scale * 100.0).round() as i32,
            (general.capsule_scale * 100.0).round() as i32,
            (general.dock_scale * 100.0).round() as i32,
        ];
        let mut tray_rows: Vec<TrayRow> = dock
            .order
            .iter()
            .map(|k| TrayRow {
                name: key_name(k),
                key: k.clone(),
                hidden: dock.hidden.iter().any(|h| h == k),
            })
            .collect();
        if let Some(snapshot) = load_snapshot() {
            tray_rows = snapshot;
        }
        let ui_scale = general.settings_font_scale;
        let content_zoom = dpi_zoom(general.settings_follow_system_dpi, system_dpi());
        let wechat_rows = load_wechat_rows(&general);
        let wechat_status = load_wechat_status(&general);
        Self {
            general,
            modules: ModuleFlags::load(),
            dock,
            weather: load_weather_config(),
            accounts: load_accounts(),
            start_pins: load_start_pins(),
            tray_rows,
            wechat_rows,
            wechat_status,
            wechat_nickname: String::new(),
            wechat_delete_armed: None,
            wechat_busy: false,
            page: 0,
            notice: String::new(),
            weather_status: String::new(),
            city_search: String::new(),
            city_rows: Vec::new(),
            wifi: WifiLocationConfig::load(),
            current_ssid: String::new(),
            wifi_bind_location: String::new(),
            mail_status: String::new(),
            feishu: load_feishu(),
            feishu_status: String::new(),
            feishu_authorizing: false,
            start_status: String::new(),
            start_admin_next: false,
            mail_form_open: false,
            combo_expanded: false,
            editing_id: None,
            delete_armed_index: None,
            watch_status: WatchStatusFile::load(),
            draft: AccountDraft::default(),
            pct,
            ui_scale,
            dpi_zoom: content_zoom,
        }
    }

    /// UI 定时调用：心跳过期后圆点会自动变成“监听未运行”。
    pub fn refresh_mail_watch_status(&mut self) {
        self.watch_status = WatchStatusFile::load();
    }

    /// 定时刷新系统 DPI：开关开启时跟随，关闭时锁回 1.0。
    pub fn refresh_dpi_zoom(&mut self) {
        self.dpi_zoom = dpi_zoom(self.general.settings_follow_system_dpi, system_dpi());
    }

    /// 把百分比写回配置草稿；不落盘，等「应用」。
    pub fn sync_percent(&mut self) {
        self.general.settings_font_scale = percent(self.pct[0]);
        self.general.capsule_font_scale = percent(self.pct[1]);
        self.general.capsule_scale = percent(self.pct[2]);
        self.general.dock_scale = percent(self.pct[3]);
        // 字号百分比直接驱动 CSS zoom，所见即所得。
        self.ui_scale = self.general.settings_font_scale;
    }

    pub fn editing_index(&self) -> Option<usize> {
        let id = self.editing_id.as_deref()?;
        self.accounts.iter().position(|a| a.id == id)
    }

    pub fn provider_names() -> Vec<String> {
        astrabar::core::mail::MAIL_PROVIDERS
            .iter()
            .map(|p| p.name.to_string())
            .chain(std::iter::once("自定义".to_string()))
            .collect()
    }

    pub fn provider_label(key: &str) -> String {
        astrabar::core::mail::MAIL_PROVIDERS
            .iter()
            .find(|p| p.key == key)
            .map(|p| p.name.to_string())
            .unwrap_or_else(|| "自定义".into())
    }

    pub fn provider_key(name: &str) -> String {
        if name == "自定义" {
            return "custom".into();
        }
        astrabar::core::mail::MAIL_PROVIDERS
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.key.to_string())
            .unwrap_or_else(|| "custom".into())
    }

    pub fn reset_draft(&mut self) {
        self.draft = AccountDraft {
            provider_key: "custom".into(),
            imap_port: "993".into(),
            smtp_port: "465".into(),
            mailbox: "INBOX".into(),
            ..Default::default()
        };
        self.editing_id = None;
        self.delete_armed_index = None;
        self.combo_expanded = false;
    }

    pub fn load_draft_from_account(&mut self, i: usize) {
        let Some(a) = self.accounts.get(i) else { return };
        self.draft = AccountDraft {
            provider_key: a.provider.clone(),
            email: a.email.clone(),
            password: a.password.clone(),
            imap_host: a.imap_host.clone(),
            imap_port: a.imap_port.to_string(),
            smtp_host: a.smtp_host.clone(),
            smtp_port: a.smtp_port.to_string(),
            mailbox: a.mailbox.clone(),
        };
        self.editing_id = Some(a.id.clone());
        self.delete_armed_index = None;
        self.combo_expanded = false;
    }
}

fn load_snapshot() -> Option<Vec<TrayRow>> {
    let rows = load_tray_snapshot();
    if rows.is_empty() {
        return None;
    }
    Some(
        rows.into_iter()
            .map(|(key, name, hidden)| TrayRow { key, name, hidden })
            .collect(),
    )
}

/// 扫描快照目录，生成列表行（头像直接内联成 data URL，WebView 不需要文件协议）。
pub fn load_wechat_rows(general: &GeneralSettings) -> Vec<WeChatRow> {
    let settings = crate::config::wechat_settings(general);
    astrabar::core::wechat::list_profiles(&settings.profiles_dir)
        .into_iter()
        .map(|profile| WeChatRow {
            id: profile.id.clone(),
            nickname: profile.nickname.clone(),
            backup_time: profile.backup_time.clone(),
            files: profile.file_count,
            logged_in: profile.is_logged_in(),
            avatar: profile
                .avatar_path()
                .map(|path| avatar_data_url(&path))
                .unwrap_or_default(),
        })
        .collect()
}

pub fn load_wechat_status(general: &GeneralSettings) -> String {
    let settings = crate::config::wechat_settings(general);
    astrabar::core::wechat::inspect(&settings).message
}

fn avatar_data_url(path: &std::path::Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    // 快照里的头像可能是 jpg 也可能是 png，按魔数选 MIME。
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        "image/jpeg"
    };
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

pub fn percent(v: i32) -> f32 {
    (v.max(70).min(200) as f32) / 100.0
}

pub fn parse_percent(text: &str) -> Option<i32> {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<i32>().ok().map(|v| v.clamp(70, 200))
}

pub fn key_name(key: &str) -> String {
    key.strip_prefix("p:")
        .or_else(|| key.strip_prefix("t:"))
        .unwrap_or(key)
        .to_string()
}

pub fn validate_account(a: &MailAccount) -> Result<(), String> {
    let email = a.email.trim();
    if email.is_empty() {
        return Err("邮箱地址不能为空".into());
    }
    let at = email.find('@');
    if at.is_none() || at == Some(0) || at == Some(email.len() - 1) {
        return Err("邮箱地址格式不对（形如 name@example.com）".into());
    }
    if a.imap_host.trim().is_empty() {
        return Err("IMAP 主机不能为空（可点上方服务商预设自动填好）".into());
    }
    if a.imap_port == 0 {
        return Err("IMAP 端口应为 1~65535 的数字（常用 993）".into());
    }
    if !a.smtp_host.trim().is_empty() && a.smtp_port == 0 {
        return Err("SMTP 端口应为 1~65535 的数字（常用 465）".into());
    }
    Ok(())
}

pub fn check_duplicates_except(accounts: &[MailAccount], except_id: Option<&str>) -> Result<(), String> {
    let skip = |a: &MailAccount| except_id == Some(a.id.as_str());
    for i in 0..accounts.len() {
        if skip(&accounts[i]) {
            continue;
        }
        for j in (i + 1)..accounts.len() {
            if skip(&accounts[j]) {
                continue;
            }
            let (a, b) = (&accounts[i], &accounts[j]);
            if a.email.eq_ignore_ascii_case(b.email.trim())
                && a.imap_host.eq_ignore_ascii_case(b.imap_host.trim())
                && a.mailbox.eq_ignore_ascii_case(b.mailbox.trim())
            {
                return Err(format!(
                    "「{}」和「{}」的邮箱/服务器/文件夹完全相同，请删掉一个或改监听文件夹",
                    a.display_name(),
                    b.display_name()
                ));
            }
        }
    }
    Ok(())
}

pub fn row_name(a: &MailAccount) -> String {
    let email = a.email.trim();
    if email.is_empty() {
        "未命名账号".into()
    } else {
        email.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_dpi_switch_drives_content_zoom() {
        // 跟随开启：WebView2 自己按 DPR 放大，CSS 不再补偿。
        assert!((dpi_zoom(true, 144) - 1.0).abs() < 0.001);
        // 跟随关闭：用倒数抵消 WebView2 的 DPR，物理尺寸保持设计值。
        assert!((dpi_zoom(false, 144) - 1.0 / 1.5).abs() < 0.001);
        assert!((dpi_zoom(false, 96) - 1.0).abs() < 0.001);
    }
}
