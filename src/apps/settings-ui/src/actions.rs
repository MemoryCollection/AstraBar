//! 设置窗口业务动作：应用/还原、天气与邮箱后台测试、开始菜单列表操作。
//! 网络走 tokio 阻塞线程池；Signal 只在 UI 任务里写。

use std::path::PathBuf;

use dioxus::prelude::*;

use astrabar::core::config::MailAccount;
use astrabar::core::wifi_locations::WifiBinding;

use crate::config;
use crate::file_dialog::resolve_lnk;
use crate::state::{
    check_duplicates_except, load_wechat_rows, load_wechat_status, validate_account, SettingsState,
    ONLINE_FAIL, ONLINE_OK,
};
use crate::state::row_name;

pub fn apply(mut st: Signal<SettingsState>) {
    let mut s = st.write();
    s.sync_percent();
    let result = (|| -> Result<(), String> {
        for (i, a) in s.accounts.iter().enumerate() {
            validate_account(a).map_err(|e| format!("{}（第 {} 个账号）：{e}", a.display_name(), i + 1))?;
        }
        check_duplicates_except(&s.accounts, None)?;
        s.general.save()?;
        s.modules.save()?;
        s.dock.save()?;
        config::save_weather_config(&s.weather)?;
        config::save_accounts(&s.accounts)?;
        config::save_start_pins(&s.start_pins)?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            s.dock.order = s.tray_rows.iter().map(|r| r.key.clone()).collect();
            s.dock.hidden = s.tray_rows.iter().filter(|r| r.hidden).map(|r| r.key.clone()).collect();
            let _ = s.dock.save();
            s.notice = "已应用，主程序将自动刷新".into();
        }
        Err(e) => s.notice = format!("保存失败：{e}"),
    }
}

pub fn revert(mut st: Signal<SettingsState>) {
    *st.write() = SettingsState::load();
}

pub fn generate_keys(mut st: Signal<SettingsState>) {
    let (private, public) = config::weather_key_paths();
    let mut s = st.write();
    match astrabar::core::weather::generate_keypair(&private, &public) {
        Ok(_) => {
            s.weather.private_key = private;
            s.weather.public_key = public;
            s.weather_status = "密钥对已生成（data 目录），请复制公钥上传和风控制台并点「应用」".into();
        }
        Err(e) => s.weather_status = format!("生成密钥失败：{e}"),
    }
}

pub fn copy_public_key(mut st: Signal<SettingsState>) {
    let (_, public) = config::weather_key_paths();
    let result = std::fs::read_to_string(&public).map_err(|e| e.to_string())
        .and_then(|text| copy_clipboard(text.trim()));
    let mut s = st.write();
    s.weather_status = match result {
        Ok(()) => "公钥已复制".into(),
        Err(e) => format!("读取公钥失败：{e}"),
    };
}

pub fn test_weather(mut st: Signal<SettingsState>) {
    st.write().weather_status = "正在测试和风接口…".into();
    let cfg = st.read().weather.clone();
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            astrabar::core::weather::fetch_all(&cfg).map(|b| b.summary())
        })
        .await;
        let msg = match result {
            Ok(Ok(summary)) => summary,
            Ok(Err(e)) => format!("测试失败：{e}"),
            Err(e) => format!("测试中断：{e}"),
        };
        st.write().weather_status = msg;
    });
}

pub fn search_city(mut st: Signal<SettingsState>) {
    let keyword = st.read().city_search.clone();
    st.write().weather_status = format!("正在搜索「{keyword}」…");
    let cfg = st.read().weather.clone();
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            astrabar::core::weather::city_search(&cfg, &keyword)
        })
        .await;
        let rows = match result {
            Ok(Ok(cities)) => cities.into_iter().take(5).map(|c| (c.label(), c.id)).collect(),
            Ok(Err(e)) => {
                st.write().weather_status = format!("搜索失败：{e}");
                Vec::new()
            }
            Err(e) => {
                st.write().weather_status = format!("搜索中断：{e}");
                Vec::new()
            }
        };
        st.write().city_rows = rows;
    });
}

pub fn auto_locate(mut st: Signal<SettingsState>) {
    st.write().weather_status = "正在自动定位…".into();
    let cfg = st.read().weather.clone();
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            astrabar::core::weather::auto_locate(&cfg)
        })
        .await;
        match result {
            Ok(Ok(city)) => {
                let mut s = st.write();
                s.weather.location = city.id.clone();
                s.weather_status = format!("已定位：{} {}", city.label(), city.id);
            }
            Ok(Err(e)) => st.write().weather_status = format!("定位失败：{e}"),
            Err(e) => st.write().weather_status = format!("定位中断：{e}"),
        }
    });
}

pub fn account_draft(s: &SettingsState) -> MailAccount {
    let mut a = MailAccount::default();
    if let Some(i) = s.editing_index() {
        let old = &s.accounts[i];
        a.id = old.id.clone();
        a.label = old.label.clone();
        a.username = old.username.clone();
        a.enabled = old.enabled;
        a.provider = old.provider.clone();
        a.imap_ssl = old.imap_ssl;
        a.smtp_ssl = old.smtp_ssl;
    } else {
        a.id = MailAccount::new_id();
        a.provider = s.draft.provider_key.clone();
        astrabar::core::mail::apply_provider(&mut a, &s.draft.provider_key);
    }
    a.email = s.draft.email.trim().to_string();
    a.password = s.draft.password.clone();
    a.imap_host = s.draft.imap_host.trim().to_string();
    a.imap_port = s.draft.imap_port.trim().parse().unwrap_or(0);
    // 143 = STARTTLS，其余按 SSL 直连。
    a.imap_ssl = a.imap_port != 143;
    a.smtp_host = s.draft.smtp_host.trim().to_string();
    a.smtp_port = s.draft.smtp_port.trim().parse().unwrap_or(0);
    a.mailbox = if s.draft.mailbox.trim().is_empty() {
        "INBOX".into()
    } else {
        s.draft.mailbox.trim().to_string()
    };
    a
}

pub fn save_account(mut st: Signal<SettingsState>) {
    let draft = {
        let s = st.read();
        account_draft(&s)
    };
    if let Err(e) = validate_account(&draft) {
        st.write().notice = format!("没保存：{e}");
        return;
    }
    let editing = st.read().editing_id.clone();
    let dup = {
        let s = st.read();
        check_duplicates_except(&s.accounts, editing.as_deref())
    };
    if let Err(e) = dup {
        st.write().notice = format!("没保存：{e}");
        return;
    }
    st.write().mail_status = format!("正在测试 {} 的 IMAP 登录…（通过后保存）", draft.email.trim());
    let test_draft = draft.clone();
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || astrabar::core::mail::test_account(&test_draft))
            .await;
        let mut s = st.write();
        match result {
            Ok(Ok(detail)) => {
                let index = editing.as_deref().and_then(|id| s.accounts.iter().position(|a| a.id == id));
                match index {
                    Some(i) => {
                        let id = s.accounts[i].id.clone();
                        let enabled = s.accounts[i].enabled;
                        let mut saved = draft;
                        saved.enabled = enabled;
                        saved.id = id.clone();
                        s.accounts[i] = saved;
                        s.online.insert(id, ONLINE_OK);
                    }
                    None => {
                        let id = draft.id.clone();
                        s.accounts.push(draft);
                        s.online.insert(id, ONLINE_OK);
                    }
                }
                match config::save_accounts(&s.accounts) {
                    Ok(()) => {
                        s.mail_form_open = false;
                        s.notice = "账号测试通过并已保存，主程序自动热加载".into();
                        s.mail_status = format!("测试通过：{detail}\n已保存。");
                    }
                    Err(e) => s.mail_status = format!("测试通过：{detail}\n写盘失败：{e}"),
                }
                s.reset_draft();
            }
            Ok(Err(e)) => {
                s.mail_status = format!("测试未通过：{e}\n账号未保存，请检查服务器/授权码后重试。");
                if let Some(id) = editing {
                    if s.accounts.iter().any(|a| a.id == id) {
                        s.online.insert(id, ONLINE_FAIL);
                    }
                }
            }
            Err(e) => s.mail_status = format!("测试中断：{e}"),
        }
    });
}

pub fn test_account(mut st: Signal<SettingsState>, i: usize) {
    let Some(account) = st.read().accounts.get(i).cloned() else { return };
    let id = account.id.clone();
    st.write().mail_status = format!("正在测试 {} 的 IMAP 登录…", account.email.trim());
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || astrabar::core::mail::test_account(&account))
            .await;
        let mut s = st.write();
        match result {
            Ok(Ok(detail)) => {
                s.online.insert(id, ONLINE_OK);
                s.notice = format!("测试通过：{detail}");
            }
            Ok(Err(e)) => {
                s.online.insert(id, ONLINE_FAIL);
                s.notice = format!("测试未通过：{e}");
            }
            Err(e) => s.notice = format!("测试中断：{e}"),
        }
    });
}

pub fn toggle_account(mut st: Signal<SettingsState>, i: usize) {
    let mut s = st.write();
    let Some(a) = s.accounts.get_mut(i) else { return };
    a.enabled = !a.enabled;
    let name = row_name(a);
    let on = a.enabled;
    match config::save_accounts(&s.accounts) {
        Ok(()) => s.notice = format!("「{name}」已{}", if on { "启用" } else { "停用" }),
        Err(e) => s.notice = format!("状态已切换但写盘失败：{e}"),
    }
}

pub fn delete_account(mut st: Signal<SettingsState>, i: usize) {
    let mut s = st.write();
    if i >= s.accounts.len() {
        return;
    }
    if s.delete_armed_index != Some(i) {
        let name = row_name(&s.accounts[i]);
        s.delete_armed_index = Some(i);
        s.notice = format!("将删除「{name}」——再点一次「确认删除」");
        return;
    }
    s.delete_armed_index = None;
    let removed = s.accounts.remove(i);
    if s.editing_id.as_deref() == Some(removed.id.as_str()) {
        s.reset_draft();
    }
    match config::save_accounts(&s.accounts) {
        Ok(()) => s.notice = format!("已删除「{}」", row_name(&removed)),
        Err(e) => s.notice = format!("已删除但写盘失败：{e}"),
    }
}

pub fn provider_changed(mut st: Signal<SettingsState>, name: &str) {
    let key = SettingsState::provider_key(name);
    let probe = if key == "custom" {
        MailAccount::default()
    } else {
        let mut a = MailAccount::default();
        astrabar::core::mail::apply_provider(&mut a, &key);
        a
    };
    let mut s = st.write();
    s.draft.provider_key = key.clone();
    s.combo_expanded = false;
    s.draft.imap_host = probe.imap_host;
    s.draft.imap_port = probe.imap_port.to_string();
    s.draft.smtp_host = probe.smtp_host;
    s.draft.smtp_port = probe.smtp_port.to_string();
    s.notice = if key == "custom" {
        "已选「自定义」：请手动填写 IMAP / SMTP 服务器和端口".into()
    } else {
        format!("已套用 {key} 预设，填邮箱和授权码后点「保存账号（先测试）」")
    };
}

pub fn add_pin_path(mut st: Signal<SettingsState>, path: PathBuf) {
    let target = resolve_lnk(&path);
    let path = target.to_string_lossy().trim().to_string();
    if path.is_empty() {
        st.write().start_status = "路径无效".into();
        return;
    }
    let mut s = st.write();
    if s.start_pins.iter().any(|p| p.path.to_lowercase() == path.to_lowercase()) {
        s.start_status = "这个应用已经在开始菜单里了".into();
        return;
    }
    let name = target.file_stem()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.clone());
    let run_as_admin = s.start_admin_next;
    s.start_pins.push(crate::config::StartPin { name, path, run_as_admin });
    s.start_status = match config::save_start_pins(&s.start_pins) {
        Ok(()) => if run_as_admin {
            "已添加到开始菜单（管理员权限）".into()
        } else {
            "已添加到开始菜单".into()
        },
        Err(e) => format!("保存失败：{e}"),
    };
}

/// 切换某个固定项的「以管理员身份运行」标记并落盘。
pub fn toggle_pin_admin(mut st: Signal<SettingsState>, i: usize) {
    let mut s = st.write();
    if let Some(pin) = s.start_pins.get_mut(i) {
        pin.run_as_admin = !pin.run_as_admin;
        let _ = config::save_start_pins(&s.start_pins);
    }
}

pub fn move_pin(mut st: Signal<SettingsState>, i: usize, delta: isize) {
    let mut s = st.write();
    let j = i as isize + delta;
    if j < 0 || j as usize >= s.start_pins.len() {
        return;
    }
    s.start_pins.swap(i, j as usize);
    let _ = config::save_start_pins(&s.start_pins);
}

pub fn remove_pin(mut st: Signal<SettingsState>, i: usize) {
    let mut s = st.write();
    if i >= s.start_pins.len() {
        return;
    }
    s.start_pins.remove(i);
    let _ = config::save_start_pins(&s.start_pins);
}

// ---- WiFi → 定位绑定 ----

/// 重新检测当前 WiFi 名称，写入状态供「绑定当前 WiFi」使用。
pub fn detect_wifi(mut st: Signal<SettingsState>) {
    st.write().current_ssid = astrabar::core::wifi_locations::current_ssid()
        .unwrap_or_default();
}

/// 把指定 SSID 绑定到指定定位。SSID 为空或定位为空时不写入；同名 SSID 覆盖旧规则。
pub fn bind_wifi(mut st: Signal<SettingsState>, ssid: String, location: String) {
    let ssid = ssid.trim().to_string();
    let location = location.trim().to_string();
    if ssid.is_empty() || location.is_empty() {
        st.write().weather_status = "WiFi 名或定位不能为空".into();
        return;
    }
    let mut s = st.write();
    let label = s.city_rows.iter()
        .find(|(_, id)| id.eq_ignore_ascii_case(&location))
        .map(|(label, _)| label.clone())
        .unwrap_or_default();
    s.wifi.bindings.retain(|b| !b.ssid.eq_ignore_ascii_case(&ssid));
    s.wifi.bindings.push(WifiBinding { ssid: ssid.clone(), location: location.clone(), label });
    s.weather_status = match s.wifi.save() {
        Ok(()) => format!("已绑定 WiFi「{ssid}」→ 定位 {location}，主程序自动生效"),
        Err(e) => format!("已加入但写盘失败：{e}"),
    };
}

/// 删除一条 WiFi 绑定并落盘。
pub fn remove_wifi_binding(mut st: Signal<SettingsState>, index: usize) {
    let mut s = st.write();
    if index >= s.wifi.bindings.len() {
        return;
    }
    let removed = s.wifi.bindings.remove(index);
    s.weather_status = match s.wifi.save() {
        Ok(()) => format!("已删除 WiFi 绑定「{}」", removed.ssid),
        Err(e) => format!("已删除但写盘失败：{e}"),
    };
}

/// 切换「按 WiFi 自动切换定位」总开关并落盘。
pub fn toggle_wifi_auto(mut st: Signal<SettingsState>) {
    let mut s = st.write();
    s.wifi.enabled = !s.wifi.enabled;
    let on = s.wifi.enabled;
    s.weather_status = match s.wifi.save() {
        Ok(()) => format!("WiFi 自动切换定位已{}", if on { "开启" } else { "关闭" }),
        Err(e) => format!("状态已切换但写盘失败：{e}"),
    };
}

/// 剪贴板纯文本写入（复制公钥）。
fn copy_clipboard(text: &str) -> Result<(), String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    unsafe {
        OpenClipboard(None).map_err(|e| e.to_string())?;
        let _ = EmptyClipboard();
        let wide = text.encode_utf16().chain(std::iter::once(0)).collect::<Vec<_>>();
        let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).map_err(|e| e.to_string())?;
        let p = GlobalLock(h) as *mut u16;
        if p.is_null() {
            let _ = CloseClipboard();
            return Err("GlobalLock 失败".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        let _ = GlobalUnlock(h);
        let result = SetClipboardData(13, Some(HANDLE(h.0)));
        let _ = CloseClipboard();
        result.map(|_| ()).map_err(|e| e.to_string())
    }
}


// ---- 微信快照 ----

/// 路径改了要落盘：主程序 Dock 与快捷方式都读同一份 settings.json。
pub fn save_wechat_paths(mut st: Signal<SettingsState>) {
    let mut s = st.write();
    match s.general.save() {
        Ok(()) => {
            let rows = load_wechat_rows(&s.general);
            s.wechat_rows = rows;
            s.wechat_status = load_wechat_status(&s.general);
            s.notice = "微信路径已保存".into();
        }
        Err(e) => s.wechat_status = format!("保存失败：{e}"),
    }
}

/// 重扫快照目录 + 重跑自检。
pub fn refresh_wechat(mut st: Signal<SettingsState>) {
    let mut s = st.write();
    let rows = load_wechat_rows(&s.general);
    s.wechat_rows = rows;
    s.wechat_status = load_wechat_status(&s.general);
    s.wechat_delete_armed = None;
}

pub fn wechat_backup(mut st: Signal<SettingsState>) {
    let nickname = st.read().wechat_nickname.clone();
    let general = st.read().general.clone();
    {
        let mut s = st.write();
        s.wechat_busy = true;
        s.wechat_status = "正在备份当前登录态…".into();
    }
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            let _ = general.save();
            let settings = crate::config::wechat_settings(&general);
            astrabar::core::wechat::backup(&nickname, &settings)
        })
        .await;
        let mut s = st.write();
        s.wechat_busy = false;
        match result {
            Ok(done) => {
                if done.ok {
                    s.wechat_nickname.clear();
                }
                s.wechat_status = done.text();
            }
            Err(e) => s.wechat_status = format!("备份中断：{e}"),
        }
        s.wechat_rows = load_wechat_rows(&s.general);
        s.wechat_delete_armed = None;
    });
}

pub fn wechat_restore(mut st: Signal<SettingsState>, id: String) {
    let general = st.read().general.clone();
    {
        let mut s = st.write();
        s.wechat_busy = true;
        s.wechat_status = "正在切换账号并启动微信…".into();
    }
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            let _ = general.save();
            let settings = crate::config::wechat_settings(&general);
            astrabar::core::wechat::restore(&id, &settings, true)
        })
        .await;
        let mut s = st.write();
        s.wechat_busy = false;
        match result {
            Ok(done) => {
                s.wechat_status = done.text();
                s.notice = done.message.clone();
            }
            Err(e) => s.wechat_status = format!("切换中断：{e}"),
        }
        s.wechat_rows = load_wechat_rows(&s.general);
    });
}

pub fn wechat_shortcut(mut st: Signal<SettingsState>, id: String) {
    let general = st.read().general.clone();
    let result = {
        let _ = general.save();
        let settings = crate::config::wechat_settings(&general);
        astrabar::core::wechat::create_desktop_shortcut(&id, &settings)
    };
    let mut s = st.write();
    match result {
        Ok(path) => {
            s.wechat_status = format!("桌面快捷方式已创建：{}", path.display());
            s.notice = "快捷方式已放到桌面".into();
        }
        Err(e) => s.wechat_status = format!("创建快捷方式失败：{e}"),
    }
}

/// 两次点击确认删除，避免误删快照。
pub fn wechat_delete(mut st: Signal<SettingsState>, id: String) {
    let mut s = st.write();
    if s.wechat_delete_armed.as_deref() != Some(id.as_str()) {
        s.wechat_delete_armed = Some(id.clone());
        s.wechat_status = format!("将删除账号 {id} 的快照——再点一次「确认删除」");
        return;
    }
    s.wechat_delete_armed = None;
    let settings = crate::config::wechat_settings(&s.general);
    let done = astrabar::core::wechat::delete(&id, &settings);
    s.wechat_status = done.text();
    s.wechat_rows = load_wechat_rows(&s.general);
}

pub fn wechat_cleanup(mut st: Signal<SettingsState>) {
    let mut s = st.write();
    let settings = crate::config::wechat_settings(&s.general);
    let done = astrabar::core::wechat::cleanup(&settings);
    s.wechat_status = done.text();
    s.wechat_rows = load_wechat_rows(&s.general);
}

/// 打开快照父目录（按钮：查看快照文件）。
pub fn open_wechat_dir(mut st: Signal<SettingsState>) {
    let dir = crate::config::wechat_profiles_dir();
    let _ = std::fs::create_dir_all(&dir);
    match std::process::Command::new("explorer.exe").arg(&dir).spawn() {
        Ok(_) => st.write().notice = "已在资源管理器中打开快照目录".into(),
        Err(e) => st.write().wechat_status = format!("打开目录失败：{e}"),
    }
}

// ---- 飞书日历 ----

/// 保存飞书配置（独立保存，不走「应用」：凭据与令牌应立即生效）。
pub fn feishu_save(mut st: Signal<SettingsState>) {
    let cfg = st.read().feishu.clone();
    match config::save_feishu(&cfg) {
        Ok(()) => st.write().feishu_status = "飞书配置已保存".into(),
        Err(e) => st.write().feishu_status = format!("保存失败：{e}"),
    }
}

/// 测试飞书连接：用当前令牌拉一次日程/任务，返回条数。
pub fn feishu_test(mut st: Signal<SettingsState>) {
    let cfg = st.read().feishu.clone();
    if !cfg.is_authorized() {
        st.write().feishu_status = "请先完成授权".into();
        return;
    }
    st.write().feishu_status = "正在连接飞书…".into();
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            let events = astrabar::core::calendar::client::fetch_events(&cfg.user_access_token)?;
            let tasks = astrabar::core::calendar::client::fetch_tasks(&cfg.user_access_token)?;
            Ok::<_, String>((events.len(), tasks.len()))
        })
        .await;
        let msg = match result {
            Ok(Ok((e, t))) => format!("连接成功 · {e} 条日程 / {t} 条任务"),
            Ok(Err(e)) => format!("连接失败：{e}"),
            Err(e) => format!("连接失败：{e}"),
        };
        st.write().feishu_status = msg;
    });
}

/// 发起 OAuth 授权：先保存 App ID/Secret，后台绑定本地回调端口、打开浏览器、收 code 换令牌。
/// 全程不阻塞 UI 线程；任何 panic 都转成状态文案，不让设置窗口退出。
pub fn feishu_authorize(mut st: Signal<SettingsState>) {
    let mut cfg = st.read().feishu.clone();
    if cfg.app_id.trim().is_empty() || cfg.app_secret.trim().is_empty() {
        st.write().feishu_status = "请先填写 App ID 和 App Secret".into();
        return;
    }
    // 回调地址固定，忽略配置里的历史输入。
    cfg.redirect_uri = astrabar::core::calendar::model::FEISHU_REDIRECT_URI.to_string();
    if let Err(e) = config::save_feishu(&cfg) {
        st.write().feishu_status = format!("保存配置失败：{e}");
        return;
    }
    let url = astrabar::core::calendar::client::authorize_url(&cfg, "astrabar-calendar");
    st.write().feishu_authorizing = true;
    st.write().feishu_status = "正在准备本地回调端口…".into();
    oauth_log("authorize begin");

    spawn(async move {
        let result = tokio::task::spawn_blocking(move || run_oauth(&cfg, &url)).await;
        let msg = match result {
            Ok(Ok(text)) => text,
            Ok(Err(e)) => format!("授权失败：{e}"),
            Err(e) => format!("授权任务异常：{e}"),
        };
        oauth_log(&msg);
        // 等待期间窗口可能已关闭：Signal 写入 panic 一律吞掉，避免崩掉进程。
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = st.write();
            s.feishu_authorizing = false;
            s.feishu = config::load_feishu();
            s.feishu_status = msg;
        }));
    });
}

/// 授权全流程（后台阻塞线程内执行）：绑定端口 → 打开浏览器 → 收 code → 换令牌 → 落盘。
fn run_oauth(cfg: &astrabar::core::calendar::model::FeishuConfig, url: &str) -> Result<String, String> {
    use std::net::TcpListener;

    // 先绑定监听再打开浏览器，避免用户授权瞬间回调到达却无人接收。
    let redirect = cfg.redirect_uri();
    let authority = redirect_authority(&redirect);
    let listener = TcpListener::bind(authority)
        .map_err(|e| format!("回调端口绑定失败（27393 可能被占用）：{e}"))?;
    oauth_log("listener bound");
    open_url(url)?;
    oauth_log("browser opened");

    let code = wait_code_on(listener)?;
    oauth_log("code received");
    let info = astrabar::core::calendar::client::exchange_code(cfg, &code)?;
    if info.access_token.is_empty() {
        return Err("授权返回空令牌".into());
    }
    let mut saved = config::load_feishu();
    saved.user_access_token = info.access_token;
    saved.refresh_token = info.refresh_token;
    saved.token_expires_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + info.expires_in;
    saved.enabled = true;
    config::save_feishu(&saved)?;
    oauth_log("token saved");
    Ok("授权成功，令牌已保存".into())
}

/// 从回调地址取 host:port（固定地址即 127.0.0.1:27393）。
fn redirect_authority(redirect_uri: &str) -> &str {
    let rest = redirect_uri
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    rest.split('/').next().filter(|s| !s.is_empty()).unwrap_or("127.0.0.1:27393")
}

/// 授权过程诊断日志，落 data/feishu-oauth.log（只记步骤，不记令牌/密钥）。
fn oauth_log(line: &str) {
    use std::io::Write;
    let cfg_path = config::config_path_for("feishu.json");
    let dir = cfg_path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let _ = std::fs::create_dir_all(dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("feishu-oauth.log"))
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "{secs} {line}");
    }
}

/// 用系统默认浏览器打开 URL。
fn open_url(url: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let u: Vec<u16> = OsStr::new(url).encode_wide().chain(std::iter::once(0)).collect();
    let op: Vec<u16> = OsStr::new("open").encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let r = ShellExecuteW(None, PCWSTR(op.as_ptr()), PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL);
        if r.0 as isize <= 32 { Err("无法打开浏览器".into()) } else { Ok(()) }
    }
}

/// 在已绑定的 listener 上等一次回调，解析 URL 的 code 参数。
/// 回调页面给浏览器一个可读的提示，避免用户看到连接失败。
fn wait_code_on(listener: std::net::TcpListener) -> Result<String, String> {
    use std::io::{Read, Write};
    use std::time::Duration;
    let _ = listener.set_nonblocking(true);
    // 最多等 180 秒；超时返回，避免设置页关闭后线程永久挂着。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() >= deadline {
                    return Err("等待授权回调超时（180 秒）".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Err(e) => return Err(format!("等待回调失败：{e}")),
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).unwrap_or(0);
    let request = String::from_utf8_lossy(&buf[..n]);
    // 第一行形如：GET /callback?code=xxx&state=yyy HTTP/1.1
    let first = request.lines().next().unwrap_or("");
    let query = first.split_whitespace().nth(1).unwrap_or("");
    let code = query
        .split('?')
        .nth(1)
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("code="))
        .unwrap_or("")
        .to_string();
    let body = "<html><body style='font-family:sans-serif;padding:40px'><h2>星坞授权完成</h2><p>可以关闭此页面返回星坞。</p></body></html>";
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
    if code.is_empty() {
        return Err("回调里没有 code 参数".into());
    }
    Ok(code)
}
